use super::*;

// The history row only exists after a link jump. Keep it reachable even if
// the unlocked editor just switched to a header without an enclosing function.
pub(super) fn positions(app: &App, out: &mut Vec<Value>) {
    let h = &app.positions;
    if h.items.len() < 2 {
        return;
    }
    let l = app.lang;
    let mut cells = vec![];
    for (cmd, label, dest, glyph) in [
        (
            "back",
            l.text("Back to", "返回"),
            h.back(),
            "icons/back.svg",
        ),
        (
            "forward",
            l.text("Forward", "前进"),
            h.forward(),
            "icons/next.svg",
        ),
    ] {
        if let Some(p) = dest {
            let tip = format!("{}  ·  L{}:{}", p.path, p.line, p.column);
            let short = cmd == "forward" && h.back().is_some();
            let title = if short {
                label.to_owned()
            } else {
                let loc = format!("L{}:{}", p.line, p.column);
                let controls = if h.back().is_some() && h.forward().is_some() {
                    104
                } else {
                    73
                };
                let width = panel_width(app).saturating_sub(controls) / 7;
                let width = width.saturating_sub(text_units(label) + loc.len() + 4);
                if width < 5 {
                    format!("{label} {loc}")
                } else {
                    format!("{label} {} · {loc}", fit(p.file(), width.min(36)))
                }
            };
            let mut b = action(&format!("pos-{}-{cmd}", h.generation), &title, glyph, &tip);
            b["compact"] = json!(short);
            cells.push(b);
        }
    }
    cells.push(icon(
        &format!("pos-{}-dismiss", h.generation),
        l.text("Clear preview jumps", "清除预览跳转记录"),
        "icons/close.svg",
    ));
    out.push(strip(cells));
}

pub(super) fn actions(app: &App, s: &SelectedSymbol, out: &mut Vec<Value>) {
    let l = app.lang;
    let label = kind_label(l, s.kind);
    let width = panel_width(app);
    let key = |cmd: &str| format!("sel-{}-{cmd}", s.stamp);
    let title = fit(&s.at.name, (width.saturating_sub(156) / 9).max(7));
    let mut spans = vec![
        json!({"text":title,"fg":"ansi:cyan","bold":true}),
        json!({"text":format!("  ·  {label}"),"dim":true}),
    ];
    if let Some(ty) = &s.ty {
        let mut name = json!({"text":format!("  {}",fit(ty,(width/12).max(8))),"bold":true});
        if s.owner.is_some() {
            name["link"] = json!(key("owner"));
        }
        spans.push(name);
    }
    let tip = format!(
        "{} · {} · L{}:{}",
        s.at.name, s.at.path, s.at.line, s.at.column
    );
    out.push(strip(vec![
        json!({"type":"text","id":"selected-symbol","tooltip":tip,"spans":spans}),
        icon(
            &key("source"),
            l.text("Open this occurrence", "打开选中的使用位置"),
            "icons/line.svg",
        ),
        icon(
            &key("clear"),
            l.text("Clear selection", "取消选中"),
            "icons/close.svg",
        ),
    ]));
    let mut buttons = vec![];
    let button = |cmd: &str, title: &str, tip: &str| json!({"type":"button","id":key(cmd),"text":title,"tooltip":tip,"subtle":true});
    if s.kind == "function" && s.target.is_some() {
        buttons.push(button(
            "peek",
            l.text("Preview", "预览实现"),
            l.text("Show the function in this panel", "在面板内查看函数实现"),
        ));
        if !app.locked {
            buttons.push(button(
                "center",
                l.text("Center", "设为中心"),
                l.text("Show calls for this function", "查看此函数的调用图"),
            ));
        }
    } else if matches!(s.kind, "member" | "variable" | "local" | "symbol") {
        if s.owner.is_some() {
            buttons.push(button(
                "owner",
                l.text("Type", "结构体"),
                l.text("Open the declaring type", "打开所属结构体"),
            ));
        }
        buttons.push(button(
            "writes",
            l.text("Writes", "看写入"),
            l.text("Writes and read-modify-write sites", "只看写入和读写位置"),
        ));
        buttons.push(button(
            "flow",
            l.text("Flow", "数据流"),
            l.text("Trace sources and uses", "追踪来源和去向"),
        ));
    } else if s.target.is_some() {
        buttons.push(button(
            "peek",
            l.text("Preview", "查看声明"),
            l.text("Preview the target", "在面板内查看目标"),
        ));
    }
    let mut refs = reference_button(app, true);
    refs["id"] = json!(key("refs"));
    refs["text"] = json!(l.text("Uses", "读写"));
    refs["subtle"] = json!(true);
    if width < 375 {
        refs.as_object_mut().unwrap().remove("icon");
    }
    refs["tooltip"] = json!(format!(
        "{} · {}",
        l.text("Read/write", "变量读写"),
        s.at.name
    ));
    buttons.insert(0, refs);
    out.push(strip(buttons));
}
