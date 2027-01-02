use crate::app::{App, View};
use crate::model::*;
use crate::source::*;
use serde_json::{Value, json};

fn snapshot(lang: &str, path: &str, text: &str) -> Value {
    json!({"language":lang,"document":1,"revision":1,"path":path,"text":text})
}
fn doc(lang: &str, text: &str) -> Doc {
    let mut d = Doc::from(&snapshot(lang, r"D:\测试\main.rs", text)).unwrap();
    d.parse();
    d
}
fn location(name: &str, line: usize) -> Place {
    Place {
        path: r"D:\work\main.rs".into(),
        name: name.into(),
        line,
        column: 4,
    }
}

#[test]
fn cortex_interrupt_and_static_helper() {
    let d = doc(
        "c",
        "static unsigned *read_adc(void) { return 0; }\nvoid TIM1_IRQHandler(void) { read_adc(); read_adc(); }",
    );
    assert_eq!(d.functions[0].place.name, "read_adc");
    let f = d.enclosing(2, 32).unwrap();
    assert_eq!(f.place.name, "TIM1_IRQHandler");
    let center = f.place.clone();
    let docs = Docs::from([(1, d)]);
    let targets = syntax_calls(&docs, &center, false);
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].line, 1);
    assert_eq!(syntax_calls(&docs, &targets[0], true), [center]);
}

#[test]
fn cpp_qualified_and_member_calls() {
    let d = doc(
        "cpp",
        "void Motor::step(int n) { timer.set(n); hw::flush(); }",
    );
    let f = &d.functions[0];
    assert_eq!(f.place.name, "step");
    assert_eq!(
        f.calls.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["set", "flush"]
    );
}

#[test]
fn rust_nested_methods_await_generics_and_strings() {
    let d = doc(
        "rust",
        r#"async fn poll(){
    fn inner(){ helper(); }
    let label = "skip()";
    // skip();
    adc.read::<u16>().await;
    bus::publish();
}"#,
    );
    assert_eq!(d.functions.len(), 2);
    assert_eq!(d.enclosing(2, 20).unwrap().place.name, "inner");
    assert_eq!(
        d.functions[0]
            .calls
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["read", "publish"]
    );
    assert_eq!(d.functions[1].calls[0].name, "helper");
    assert!(d.word(3, 19).is_none());
}

#[test]
fn highlights_ignore_substrings_strings_comments_and_survive_unicode_edit() {
    let mut d = doc(
        "rust",
        "fn run() {\r\n    let 速度 = 0; let 速度表 = \"速度\"; // 速度\r\n    set(速度);\r\n}",
    );
    let marks = ["速度".into(), "set".into(), String::new(), String::new()];
    assert_eq!(
        d.colors(7, &marks)["data"],
        json!([2, 9, 2, 0, 3, 5, 3, 1, 3, 9, 2, 0])
    );
    d.change(&json!({"baseRevision":1,"revision":2,"changes":[
        {"start":{"line":2,"column":9},"end":{"line":2,"column":11},"text":"new_speed"},
        {"start":{"line":3,"column":1},"end":{"line":3,"column":1},"text":"\n"}
    ]}))
    .unwrap();
    d.parse();
    assert_eq!(d.colors(7, &marks)["data"], json!([4, 5, 3, 1, 4, 9, 2, 0]));
    assert_eq!(d.word(4, 10), Some("速度"));
    assert_eq!(d.colors(7, &Marks::default())["data"], json!([]));
}

#[test]
fn revision_and_bounds_reject_bad_edits() {
    let mut d = doc("rust", "fn f(){}");
    assert!(
        d.change(&json!({"baseRevision":9,"revision":2,"changes":[]}))
            .is_none()
    );
    assert!(
        d.change(&json!({"baseRevision":1,"revision":2,"changes":[
        {"start":{"line":2,"column":1},"end":{"line":2,"column":8},"text":""}]}))
            .is_none()
    );
    assert!(
        d.change(&json!({"revision":2,"text":"fn next() {}"}))
            .is_some()
    );
    assert!(d.dirty);
    assert!(d.offset(1, 0).is_none());
    assert!(d.offset(0, 1).is_none());
    assert!(d.offset(1, 100).is_none());
}

#[test]
fn non_bmp_unicode_position_round_trips() {
    for (enc, n) in [("utf-8", 8), ("utf-16", 4), ("utf-32", 3)] {
        assert_eq!(units("测🚀a", enc), n);
        assert_eq!(scalar_column("测🚀abc", n, enc), 4);
    }
}

#[test]
fn history_keeps_sibling_branches_and_is_bounded() {
    let mut trail = Trail::default();
    let a = location("main", 1);
    let b = location("timer", 4);
    let c = location("motor", 10);
    for p in [&a, &b, &a, &c, &a, &b] {
        trail.visit(p);
    }
    assert_eq!(trail.items.len(), 3);
    assert_eq!(trail.current, Some(1));
    assert_eq!(trail.items[2].0, Some(0));
    for line in 20..197 {
        trail.visit(&location("func", line));
    }
    assert_eq!(trail.items.len(), 160);
    assert_eq!(trail.items[0].0, None);
    assert_eq!(trail.parent(), Some(158));
}

#[test]
fn cycles_do_not_expand_and_duplicate_nodes_are_removed() {
    let mut graph = Graph {
        center: Some(location("main", 1)),
        ..Graph::default()
    };
    graph.populate(
        None,
        Direction::Out,
        vec![Hit::local(location("run", 2)); 2],
        "fake",
    );
    graph.populate(
        Some(0),
        Direction::Out,
        vec![Hit::local(location("main", 1))],
        "fake",
    );
    assert_eq!(graph.nodes.len(), 2);
    assert!(graph.nodes[1].looped);
    assert_eq!(graph.nodes[0].children, [1]);
}

#[cfg(windows)]
#[test]
fn same_file_uri_normalization_keeps_data_and_rejects_other_documents() {
    let d = doc("rust", "fn main() {}");
    let item = json!({"uri":"file:///d%3A/%E6%B5%8B%E8%AF%95/main.rs","data":{"id":35}});
    let verified = local_item(&item, &d).unwrap();
    assert_eq!(verified["uri"], "file:///D:/%E6%B5%8B%E8%AF%95/main.rs");
    assert_eq!(verified["data"], item["data"]);
    assert!(local_item(&json!({"uri":"file:///D:/elsewhere.rs"}), &d).is_none());
    assert!(local_item(&json!({"uri":"https://example.invalid/"}), &d).is_none());
}

#[test]
fn preview_handles_column_encoding_and_outdated_lines() {
    let mut v = Preview::new(
        Hit {
            place: location("fun", 2),
            encoded: Some((9, "utf-16".into())),
        },
        Default::default(),
    );
    v.fill("header\n/*🚀*/fn fun(){}", "buffer", None);
    assert_eq!(v.hit.place.column, 9);
    assert_eq!(v.snippet, "header\n/*🚀*/fn fun(){}");
    let mut old = Preview::new(Hit::local(location("fun", 60)), Default::default());
    old.fill("hello", "buffer", None);
    assert!(old.snippet.is_empty() && old.info.contains("Refresh"));
    let prefix = format!("/*{}*/ int ", "长行".repeat(90));
    let mut at = location("rpm", 1);
    at.column = prefix.chars().count() + 1;
    let mut view = Preview::new(Hit::local(at.clone()), Default::default());
    view.fill(&format!("{prefix}rpm = 2;"), "buffer", None);
    assert!(view.snippet.starts_with('…') && view.snippet.contains("rpm = 2;"));
    assert_eq!(view.hit.place, at);
}

#[test]
fn preview_fill_extends_through_function_end_and_caps_length() {
    let mut body = String::from("void f(){\n");
    for i in 0..20 {
        body.push_str(&format!("    step{i}();\n"));
    }
    body.push_str("}\nvoid g(){}\n");
    let mut v = Preview::new(Hit::local(location("f", 1)), Default::default());
    v.fill(&body, "buffer", Some(22));
    assert_eq!(v.snippet.lines().count(), 22);
    assert!(v.snippet.ends_with('}'));
    assert!(v.info.ends_with("L1–22"));
    assert!(!v.info.contains('…'));

    let mut long = String::from("void f(){\n");
    for i in 0..MAX_PREVIEW_LINES {
        long.push_str(&format!("    step{i}();\n"));
    }
    long.push_str("}\n");
    let mut v = Preview::new(Hit::local(location("f", 1)), Default::default());
    v.fill(&long, "buffer", Some(MAX_PREVIEW_LINES + 2));
    assert_eq!(v.snippet.lines().count(), MAX_PREVIEW_LINES);
    assert!(v.info.ends_with('…'));
}

#[test]
fn indexed_offsets_map_across_crlf_and_lf_text() {
    let lf = "void f(){\n    one();\n}\n";
    let end_lf = lf.find("}\n").unwrap() + 1;
    assert_eq!(indexed_end_line(lf, end_lf, Some(lf.len())), Some(3));
    let crlf = lf.replace('\n', "\r\n");
    let end_crlf = crlf.find("}\r\n").unwrap() + 1;
    assert_eq!(indexed_end_line(lf, end_crlf, Some(crlf.len())), Some(3));
    assert_eq!(indexed_end_line(&crlf, end_lf, Some(lf.len())), Some(3));
    assert_eq!(indexed_end_line(&crlf, end_crlf, Some(crlf.len())), Some(3));
    assert_eq!(indexed_end_line(lf, end_lf, None), None);
    assert_eq!(indexed_end_line(lf, 9999, Some(lf.len())), None);
}

fn preview_rendered_lines(app: &App) -> Vec<String> {
    fn find(v: &Value) -> Option<Vec<String>> {
        if v.get("id")
            .and_then(Value::as_str)
            .is_some_and(|s| s.starts_with("preview-lines-"))
        {
            return Some(
                v["children"]
                    .as_array()?
                    .iter()
                    .filter_map(|line| {
                        let spans = line["children"][0]["spans"].as_array()?;
                        Some(
                            spans
                                .iter()
                                .filter_map(|s| s.as_str().or_else(|| s["text"].as_str()))
                                .collect::<String>(),
                        )
                    })
                    .collect(),
            );
        }
        match v {
            Value::Array(xs) => xs.iter().find_map(find),
            Value::Object(_) => v.as_object()?.values().find_map(find),
            _ => None,
        }
    }
    find(&Value::Array(crate::ui::render(app))).unwrap_or_default()
}

#[test]
fn eye_preview_shows_the_whole_long_function_from_the_editor_buffer() {
    let mut a = App::default();
    a.opened = true;
    a.width = 624;
    a.height = 950;
    a.subscribed = true;
    let mut text = String::from("void Run(){\n");
    for i in 0..24 {
        text.push_str(&format!("    Step{i}();\n"));
    }
    text.push_str("}\n");
    let mut d = Doc::new("D:/work/long.c", "c", text, 1);
    d.parse();
    a.docs.insert(1, d);
    a.active = Some((1, 1, 6));
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "Run");
    eye(&mut a, "root");
    let view = a.preview.as_ref().unwrap();
    assert_eq!(view.snippet.lines().count(), 26);
    assert!(view.snippet.ends_with('}'));
    assert!(view.info.contains("L1–26"));
    let lines = preview_rendered_lines(&a);
    assert_eq!(lines.len(), 26);
    assert!(lines[24].contains("Step23();"));
    assert!(lines[25].ends_with('}'));
}

#[test]
fn eye_preview_shows_the_whole_long_function_from_an_indexed_workspace_file() {
    let mut a = ready();
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[]}}));
    let mut text = String::from("// header\nvoid external(void)\n{\n");
    for i in 0..24 {
        text.push_str(&format!("    Step{i}();\n"));
    }
    text.push_str("}\n");
    let d = Doc::new(r"D:\work\other.c", "c", text.clone(), 1);
    a.index.set_test_table(vec![d]);
    a.graph = Graph::default();
    a.graph.center = Some(location("run", 1));
    a.graph.populate(
        None,
        Direction::In,
        vec![Hit::local(Place {
            path: r"D:\work\other.c".into(),
            name: "external".into(),
            line: 2,
            column: 6,
        })],
        "test",
    );
    a.outbox.clear();
    eye(&mut a, 0);
    let req = query(&a, "winc/readFile");
    a.receive(&json!({"id":req,"result":{"text":text}}));
    let view = a.preview.as_ref().unwrap();
    assert_eq!(view.snippet.lines().count(), 28);
    assert!(view.snippet.ends_with('}'));
    assert!(view.info.contains("Workspace file"));
    assert!(view.info.contains("L1–28"));
    let lines = preview_rendered_lines(&a);
    assert_eq!(lines.len(), 28);
    assert!(lines[26].contains("Step23();"));
    assert!(lines[27].ends_with('}'));
}

#[test]
fn macro_preview_stays_within_its_definition_and_conditions() {
    let text = r#"#define A 1
#define B(x) \
    ((x) + A)
#define C 3
#if defined(BOARD)
#define D(x) \
    ((x) > A)
#else
#define D(x) 0
#endif
#define E 5
"#;
    let mut b = Preview::new(Hit::local(location("B", 2)), Default::default());
    b.fill(text, "buffer", None);
    assert_eq!(b.snippet, "#define B(x) \\\n    ((x) + A)");
    assert_eq!(b.info, "buffer  ·  L2–3");

    let mut d = Preview::new(Hit::local(location("D", 6)), Default::default());
    d.fill(text, "buffer", None);
    assert_eq!(
        d.snippet,
        "#if defined(BOARD)\n#define D(x) \\\n    ((x) > A)\n#else"
    );
    assert_eq!(d.info, "buffer  ·  L5–8");

    let mut alt = Preview::new(Hit::local(location("D", 9)), Default::default());
    alt.fill(text, "buffer", None);
    assert_eq!(alt.snippet, "#else\n#define D(x) 0\n#endif");
    assert_eq!(alt.info, "buffer  ·  L8–10");

    let mut e = Preview::new(Hit::local(location("E", 11)), Default::default());
    e.fill(text, "buffer", None);
    assert_eq!(e.snippet, "#define E 5");
    assert_eq!(e.info, "buffer  ·  L11–11");
}

#[test]
fn macro_preview_ignores_nearby_blocks_and_stops_before_conditionals() {
    let text = r#"#if A
// gap
// gap
#define M 1
#endif
#if X
#define X_MACRO \
#if B
#define INNER 1
#endif
#endif
"#;
    let mut m = Preview::new(Hit::local(location("M", 4)), Default::default());
    m.fill(text, "buffer", None);
    assert_eq!(m.snippet, "#define M 1");
    assert_eq!(m.info, "buffer  ·  L4–4");

    let mut x = Preview::new(Hit::local(location("X_MACRO", 7)), Default::default());
    x.fill(text, "buffer", None);
    assert_eq!(x.snippet, "#if X\n#define X_MACRO \\");
    assert_eq!(x.info, "buffer  ·  L6–7");

    let mut inner = Preview::new(Hit::local(location("INNER", 9)), Default::default());
    inner.fill(text, "buffer", None);
    assert_eq!(inner.snippet, "#if B\n#define INNER 1\n#endif");
    assert_eq!(inner.info, "buffer  ·  L8–10");
}

#[test]
fn macro_preview_after_auto_preview_keeps_the_adjacent_condition_guard() {
    let mut a = App::default();
    a.opened = true;
    a.subscribed = true;
    a.width = 624;
    a.height = 950;
    let source = "#define LIMIT 87U\n#if defined(BOARD)\n#define STATUS(n) \\\n    ((n) > LIMIT)\n#endif\n#define OTHER 1\nvoid Run(void){ STATUS(1); }\n";
    let mut d = Doc::new("D:/work/macros.h", "c", source.into(), 1);
    d.parse();
    a.docs.insert(1, d);
    a.active = Some((1, 7, 17));
    a.panel = crate::app::Panel::Graph;
    a.refresh();
    click(&mut a, "auto-preview");
    let view = a.preview.as_ref().unwrap();
    assert_eq!(view.hit.place.name, "STATUS");
    assert_eq!(view.hit.place.line, 3);
    assert_eq!(
        view.snippet,
        "#if defined(BOARD)\n#define STATUS(n) \\\n    ((n) > LIMIT)\n#endif"
    );
    assert!(!view.snippet.contains("OTHER"));
    assert!(view.info.contains("L2–5"));
    let lines = preview_rendered_lines(&a);
    assert_eq!(lines.len(), 4);
    assert!(lines[1].contains("STATUS(n)"));
    assert!(lines[3].contains("#endif"));
}

fn ready() -> App {
    let mut a = App::default();
    a.receive(&event("winc/pageOpened", json!({"page":"explore"})));
    a.receive(&event(
        "winc/documentOpened",
        snapshot(
            "rust",
            r"D:\work\main.rs",
            "fn run() { tick(); }\nfn tick() {}",
        ),
    ));
    a.active = Some((1, 1, 4));
    a.refresh();
    a
}
fn query(app: &App, method: &str) -> u64 {
    app.outbox
        .iter()
        .rev()
        .find(|e| e["method"] == method)
        .unwrap()["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn stale_server_replies_cannot_replace_new_graph() {
    let mut a = ready();
    let old = query(&a, "winc/lspServers");
    a.active = Some((1, 2, 4));
    a.refresh();
    let latest = query(&a, "winc/lspServers");
    assert_ne!(old, latest);
    a.receive(&json!({"id":old,"result":{"servers":[]}}));
    assert!(a.graph.nodes.is_empty());
    a.receive(&json!({"id":latest,"error":{"code":-32002}}));
    assert_eq!(a.graph.nodes[0].hit.place.name, "run");
    assert_eq!(a.graph.center.as_ref().unwrap().name, "tick");
    assert!(!a.loading);
}

#[test]
fn locked_graph_retains_focus_and_new_workspace_drops_state() {
    let mut a = ready();
    a.receive(&event("winc/click", json!({"id":"lock"})));
    a.active = Some((1, 2, 4));
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "run");
    a.receive(&event("winc/click", json!({"id":"lock"})));
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "tick");
    a.marks[0] = "tick".into();
    a.receive(&event("winc/workspaceChanged", json!({})));
    assert!(a.docs.is_empty() && a.trail.items.is_empty() && a.graph.center.is_none());
    assert_eq!(a.marks, Marks::default());
}

#[test]
fn lock_action_shortcut_toggles_the_graph_pin() {
    let mut a = ready();
    assert!(!a.locked);
    a.receive(&event("winc/action", json!({"action":"lock"})));
    assert!(a.locked);
    a.receive(&event("winc/action", json!({"action":"lock"})));
    assert!(!a.locked);
}

#[test]
fn bookmarks_capture_exact_cursor_position_and_keep_notes() {
    let mut a = App::default();
    a.opened = true;
    let text = "void Run(void){\n    int value = 1;\n    value++;\n}\nvoid Idle(void){}\n";
    let mut d = Doc::new(r"D:\work\main.c", "c", text.into(), 1);
    d.parse();
    a.docs.insert(1, d);
    // A completely different graph centre must not affect the saved cursor.
    a.graph.center = Some(Place {
        path: r"D:\work\main.c".into(),
        name: "Run".into(),
        line: 1,
        column: 1,
    });
    click(&mut a, "tags");
    let req = query(&a, "winc/getEditor");
    assert_eq!(
        a.outbox.iter().rev().find(|m| m["id"] == req).unwrap()["params"],
        json!({"text":false})
    );
    let editor = json!({
        "document":1, "revision":1, "path":r"D:\work\main.c", "language":"c",
        "selections":[{"start":{"line":3,"column":7},"end":{"line":3,"column":7}}]
    });
    a.receive(&json!({"id":req,"result":editor}));
    assert_eq!(a.task, crate::app::Task::Bookmarks);
    let target = a.bookmark_target.clone().unwrap();
    assert_eq!(
        (
            target.path.as_str(),
            target.name.as_str(),
            target.line,
            target.column
        ),
        (r"D:\work\main.c", "value", 3, 7)
    );
    let rendered = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(rendered.contains("bookmarks-panel"));
    assert!(rendered.contains("bookmark-note"));
    assert!(rendered.contains("bookmark-save"));
    a.receive(&event(
        "winc/input",
        json!({"page":"explore","id":"bookmark-note","value":"inspect loop counter"}),
    ));
    click(&mut a, "tab-analysis");
    click(&mut a, "tags");
    assert!(!a.bookmark_busy());
    assert_eq!(a.bookmark_draft, "inspect loop counter");
    click(&mut a, "bookmark-save");
    let req = query(&a, "winc/getEditor");
    a.receive(&json!({"id":req,"result":editor}));
    assert_eq!(a.project.bookmarks.len(), 1);
    assert_eq!(a.project.bookmarks[0].place.line, 3);
    assert_eq!(a.project.bookmarks[0].place.column, 7);
    assert_eq!(a.project.bookmarks[0].place.name, "value");
    assert_eq!(a.project.bookmarks[0].note, "inspect loop counter");
    let rendered = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(rendered.contains("bookmark-open-0") && rendered.contains("inspect loop counter"));
    click(&mut a, "bookmark-edit-0");
    assert_eq!(a.bookmark_edit, Some(0));
    assert_eq!(a.bookmark_edit_draft, "inspect loop counter");
    a.receive(&event(
        "winc/input",
        json!({"page":"explore","id":"bookmark-edit-text","value":"updated note"}),
    ));
    click(&mut a, "tab-project");
    click(&mut a, "tags");
    assert!(!a.bookmark_busy());
    assert_eq!(a.bookmark_edit, Some(0));
    assert_eq!(a.bookmark_edit_draft, "updated note");
    a.receive(&event(
        "winc/submit",
        json!({"page":"explore","id":"bookmark-edit-text","value":"submitted note"}),
    ));
    assert_eq!(a.project.bookmarks[0].note, "submitted note");
    assert_eq!(a.bookmark_draft, "submitted note");
    click(&mut a, "bookmark-open-0");
    let jump = a
        .outbox
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/openFile")
        .unwrap();
    assert_eq!(jump["params"]["line"], 3);
    assert_eq!(jump["params"]["column"], 7);
    click(&mut a, "bookmark-delete-0");
    assert!(a.project.bookmarks.is_empty());
}

#[test]
fn bookmark_shortcut_toggles_only_the_current_cursor_location() {
    let mut a = App::default();
    a.opened = true;
    let text = "void Run(void){\n    value++;\n}\n";
    let mut d = Doc::new(r"D:\work\main.c", "c", text.into(), 1);
    d.parse();
    a.docs.insert(1, d);
    let editor = json!({
        "document":1, "revision":1, "path":r"D:\work\main.c", "language":"c",
        "selections":[{"start":{"line":2,"column":9},"end":{"line":2,"column":9}}]
    });
    a.receive(&event("winc/action", json!({"action":"bookmark"})));
    let req = query(&a, "winc/getEditor");
    a.receive(&json!({"id":req,"result":editor}));
    assert_eq!(a.project.bookmarks.len(), 1);
    assert_eq!(a.project.bookmarks[0].place.line, 2);
    assert_eq!(a.project.bookmarks[0].place.column, 9);
    assert_eq!(a.project.bookmarks[0].place.name, "value");
    a.receive(&event("winc/action", json!({"action":"bookmark"})));
    let req = query(&a, "winc/getEditor");
    a.receive(&json!({"id":req,"result":editor}));
    assert!(a.project.bookmarks.is_empty());
}

#[test]
fn independent_mark_slots_are_stable_and_reusable() {
    let mut app = App::default();
    let mut r = snapshot(
        "rust",
        r"D:\work\main.rs",
        "fn run(a:i32,b:i32,c:i32,d:i32,e:i32){}",
    );
    app.receive(&event("winc/documentOpened", r.clone()));
    for column in [8, 14, 20, 26, 32, 14, 32] {
        let at = json!({"line":1,"column":column});
        r["selections"] = json!([{"start":at,"end":at}]);
        app.receive(&event("winc/action", json!({"action":"mark"})));
        let id = query(&app, "winc/getEditor");
        app.receive(&json!({"id":id,"result":r}));
    }
    assert_eq!(app.marks, ["a", "e", "c", "d"]);
    let colors = app.docs[&1].colors(1, &app.marks);
    assert_eq!(
        colors["data"],
        json!([1, 8, 1, 0, 1, 20, 1, 2, 1, 26, 1, 3, 1, 32, 1, 1])
    );
}

#[test]
fn mixed_lsp_support_falls_back_only_for_missing_direction() {
    let mut app = ready();
    let id = query(&app, "winc/lspServers");
    app.receive(&json!({"id":id,"result":{"servers":[{"name":"test","encoding":"utf-16"}]}}));
    let id = query(&app, "winc/lspRequest");
    app.receive(
        &json!({"id":id,"result":{"result":[{"name":"run","uri":"file:///D:/work/main.rs"}]}}),
    );
    let requests: Vec<_> = app
        .outbox
        .iter()
        .filter(|m| {
            m["params"]["method"]
                .as_str()
                .is_some_and(|method| method.starts_with("callHierarchy/"))
        })
        .map(|m| m["id"].clone())
        .collect();
    assert_eq!(requests.len(), 2);
    app.receive(&json!({"id":requests[1],"error":{"code":-32601}}));
    assert!(app.loading);
    app.receive(&json!({"id":requests[0],"result":{"result":[]}}));
    assert_eq!(app.graph.source[0], "test");
    assert!(app.graph.source[1].contains("Syntax"));
    assert_eq!(
        app.graph.nodes[app.graph.roots[1][0]].hit.place.name,
        "tick"
    );
    assert!(!app.loading);
}

#[test]
fn stdio_accepts_multiple_headers_and_limits_frame_size() {
    let body = r#"{"text":"电机"}"#;
    let data = format!(
        "Content-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(
        crate::read(&mut data.as_bytes()).unwrap().unwrap()["text"],
        "电机"
    );
    assert!(crate::read(&mut &b"Content-Length: 999999999\r\n\r\n"[..]).is_err());
}

#[test]
fn autosar_wrappers_keep_the_real_declarator_and_columns() {
    let text = r#"#define FUNC(r, section) r
#define P2VAR(t, a, b) t *
#define CREATE_CALLBACK(name) void name(void)
FUNC(void, APP_CODE) Motor_Control(void) { sample_input(); }
STATIC FUNC(Std_ReturnType, APP_CODE) ReadTemp(
  P2VAR(uint16, AUTOMATIC, APP_DATA) value) { sample_input(); }
CREATE_CALLBACK(on_change) { sample_input(); }
s16_t sample_input(void) { read_channel(); }
void read_channel(void) {}"#;
    for lang in ["c", "cpp"] {
        let d = doc(lang, text);
        let names: Vec<_> = d.functions.iter().map(|f| f.place.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Motor_Control",
                "ReadTemp",
                "on_change",
                "sample_input",
                "read_channel"
            ],
            "{lang} {:#?}",
            d.functions
        );
        for f in &d.functions {
            let p = &f.place;
            assert_eq!(d.word(p.line, p.column), Some(p.name.as_str()));
            assert_eq!(p.column, d.line(p.line).find(&p.name).unwrap() + 1);
            assert_eq!(d.enclosing(p.line, p.column).unwrap().place, *p);
        }
        let center = d.functions[3].place.clone();
        let docs = Docs::from([(1, d)]);
        assert_eq!(
            syntax_calls(&docs, &center, true)
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["Motor_Control", "ReadTemp", "on_change"]
        );
        assert_eq!(syntax_calls(&docs, &center, false)[0].name, "read_channel");
    }
}

#[test]
fn custom_autosar_macro_wrappers_keep_call_graph_edges_in_c_and_cpp() {
    for lang in ["c", "cpp"] {
        let mut header = Doc::new(
            r"D:\work\motor.h",
            lang,
            "APP_FUNC(void, APP_CODE) Motor_Start(void);\n".into(),
            1,
        );
        header.parse();
        let mut motor = Doc::new(
            r"D:\work\motor.c",
            lang,
            "#define APP_FUNC(ret, code) ret\n\
             #define RUNNABLE(name) void name(void)\n\
             APP_FUNC(void, APP_CODE) Motor_Start(void) { Scale(); }\n\
             void Scale(void) {}\n"
                .into(),
            1,
        );
        motor.parse();
        let mut caller = Doc::new(
            r"D:\work\caller.c",
            lang,
            "TASK(TenMillisecondTask) {\n    Motor_Start();\n}\n\
             RUNNABLE(PeriodicTask) { OneShotHelper(); }\n\
             void Idle(void) { PeriodicTask(); }\n\
             void OneShotHelper(void) { Motor_Start(); }\n"
                .into(),
            1,
        );
        caller.parse();
        assert_eq!(
            motor
                .functions
                .iter()
                .map(|f| f.place.name.as_str())
                .collect::<Vec<_>>(),
            ["Motor_Start", "Scale"],
            "{lang} motor"
        );
        assert!(
            motor
                .functions
                .iter()
                .flat_map(|f| f.calls.iter())
                .any(|c| c.name == "Scale"),
            "{lang} body call"
        );
        assert!(
            header
                .declarations
                .iter()
                .any(|d| d.place.name == "Motor_Start"),
            "{lang} declaration"
        );
        assert_eq!(
            caller
                .functions
                .iter()
                .map(|f| f.place.name.as_str())
                .collect::<Vec<_>>(),
            [
                "TenMillisecondTask",
                "PeriodicTask",
                "Idle",
                "OneShotHelper"
            ],
            "{lang} caller"
        );
        assert!(
            caller.functions[0].calls.iter().all(|c| c.name != "TASK"),
            "{lang} wrapper call leaked"
        );
        let docs = Docs::from([(1, header), (2, motor), (3, caller)]);
        let task = &docs[&3].functions[0].place;
        let calls = syntax_calls(&docs, task, false);
        assert_eq!(
            calls.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["Motor_Start"],
            "{lang}"
        );
        assert_eq!(calls[0].path, r"D:\work\motor.c");
        let task_calls = syntax_calls(&docs, calls.first().unwrap(), true);
        assert!(
            task_calls.iter().any(|p| p.name == "TenMillisecondTask"),
            "{lang} incoming: {task_calls:?}"
        );
        let idle = &docs[&3].functions[2].place;
        let periodic = syntax_calls(&docs, idle, false);
        assert_eq!(
            periodic.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["PeriodicTask"],
            "{lang}"
        );
        assert_eq!(periodic[0].path, r"D:\work\caller.c");
        assert_eq!(periodic[0].line, 4);
        if lang == "cpp" {
            let mut external = Doc::new(
                r"D:\work\external.cpp",
                "cpp",
                "extern \"C\" {\nAPP_FUNC(void, CODE) ExternCall(void) {}\n}\nvoid Run(void) { ExternCall(); }\n"
                    .into(),
                1,
            );
            external.parse();
            assert_eq!(
                external
                    .functions
                    .iter()
                    .map(|f| f.place.name.as_str())
                    .collect::<Vec<_>>(),
                ["ExternCall", "Run"],
                "cpp extern C wrapper"
            );
        }
    }
}

#[test]
fn autosar_call_wrapper_macros_expand_to_function_edges() {
    for lang in ["c", "cpp"] {
        let mut header = Doc::new(
            r"D:\work\include\SchM_Can.h",
            lang,
            "# define SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1() SuspendAllInterrupts()\n\
             #define CAN_LEAVE() SuspendAllInterrupts()\n"
                .into(),
            1,
        );
        header.parse();
        let mut motor = Doc::new(
            r"D:\work\motor.c",
            lang,
            "FUNC(void, OS_CODE) SuspendAllInterrupts(void)\n{\n    PAL_DisableInterrupts();\n}\n\
             void PAL_DisableInterrupts(void) {}\n"
                .into(),
            1,
        );
        motor.parse();
        let mut task = Doc::new(
            r"D:\work\task.c",
            lang,
            "void Task(void) {\n    SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1();\n    CAN_LEAVE();\n}\n"
                .into(),
            1,
        );
        task.parse();
        assert_eq!(
            motor
                .functions
                .iter()
                .map(|f| f.place.name.as_str())
                .collect::<Vec<_>>(),
            ["SuspendAllInterrupts", "PAL_DisableInterrupts"],
            "{lang} motor"
        );
        let docs = Docs::from([(1, header), (2, motor), (3, task)]);
        let index = crate::index::Index::default();
        let search = index.search(&docs);
        let task_fn = &docs[&3].functions[0].place;
        let relations = search.calls(task_fn, false);
        let suspend_rel = relations
            .iter()
            .find(|r| r.place.name == "SuspendAllInterrupts")
            .unwrap_or_else(|| panic!("{lang} outgoing {relations:?}"));
        assert_eq!(suspend_rel.place.path, r"D:\work\motor.c");
        assert!(!suspend_rel.unresolved);
        assert!(!suspend_rel.is_macro);
        assert_eq!(
            suspend_rel.sites.len(),
            2,
            "{lang} both macro invocations: {suspend_rel:?}"
        );
        assert_eq!(suspend_rel.sites[0].line, 2, "{lang} call site line");
        assert_eq!(suspend_rel.sites[0].column, 5, "{lang} call site column");
        assert_eq!(suspend_rel.sites[1].line, 3, "{lang} second wrapper line");
        let via = suspend_rel
            .via
            .as_ref()
            .unwrap_or_else(|| panic!("{lang} macro provenance missing"));
        assert_eq!(via.macros[0], "SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1");
        assert!(via.expansion.contains("SuspendAllInterrupts"));
        assert!(via.detail().contains("SuspendAllInterrupts"));
        assert!(
            relations
                .iter()
                .any(|r| r.is_macro && r.place.name == "SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1"),
            "{lang} macro relation remains visible"
        );
        let suspend = &docs[&2].functions[0].place;
        let callers = search.calls(suspend, true);
        assert_eq!(
            callers
                .iter()
                .map(|r| r.place.name.as_str())
                .collect::<Vec<_>>(),
            ["Task"],
            "{lang} incoming callers"
        );
        assert_eq!(callers[0].sites.len(), 2, "{lang} incoming macro sites");
        assert_eq!(callers[0].sites[0].line, 2);
        assert!(callers[0].via.is_some(), "{lang} incoming provenance");
    }
}

#[test]
fn autosar_task_isr_alarm_and_runnable_roles_are_detected() {
    for lang in ["c", "cpp"] {
        let parsed = doc(
            lang,
            "TASK(Task10ms) {}\nISR(CanRxIsr) {}\nALARMCALLBACK(AlarmCb) {}\nRUNNABLE(RunTenMs) {}\nFUNC(void, CODE) Helper(void) {}\n",
        );
        let roles: Vec<_> = parsed
            .functions
            .iter()
            .map(|f| (f.place.name.as_str(), f.role))
            .collect();
        assert_eq!(
            roles,
            [
                ("Task10ms", FunctionRole::Task),
                ("CanRxIsr", FunctionRole::Isr),
                ("AlarmCb", FunctionRole::Alarm),
                ("RunTenMs", FunctionRole::Runnable),
                ("Helper", FunctionRole::Normal),
            ],
            "{lang}"
        );
    }
}

#[test]
fn function_wrapper_prefix_preserves_ordinary_functions_and_calls() {
    for lang in ["c", "cpp"] {
        let parsed = doc(
            lang,
            "int CREATE_BUFFER(int n) { return n; }\nCREATE_HANDLER(poll) { CREATE_BUFFER(1); }",
        );
        assert_eq!(parsed.functions.len(), 2);
        assert_eq!(parsed.functions[0].place.name, "CREATE_BUFFER");
        assert_eq!(parsed.functions[1].place.name, "poll");
        assert_eq!(parsed.functions[1].calls[0].name, "CREATE_BUFFER");
    }
}

#[test]
fn masking_skips_literals_comments_and_directives_and_handles_multiline_arguments() {
    let prefix = "#define WRAP(x) \\\r\n FUNC(void, CODE) x\r\n/* FUNC(void,C) bogus() */\n// FUNC(a,b) fake\nconst char *s=\"FUNC(a,b) wrong\";\n";
    let decl =
        "FUNC /* ) */ (TYPE(1,2),\r\n CODE) /*🚀*/ ReadData(P2CONST(u8,A,B) p){ READ_ADC(); }";
    let text = format!("{prefix}{decl}");
    let masked = crate::c_macros::mask(&text).unwrap();
    assert_eq!(masked.len(), text.len());
    assert_eq!(&masked[..prefix.len()], prefix.as_bytes());
    let d = doc("c", &text);
    let f = d.functions.last().unwrap();
    assert_eq!(f.place.name, "ReadData");
    assert_eq!(f.place.column, " CODE) /*🚀*/ ".chars().count() + 1);
    assert_eq!(f.calls[0].name, "READ_ADC");
    assert_eq!(d.prefix(&f.place), " CODE) /*🚀*/ ");
    assert!(crate::c_macros::mask("FUNC(x) ; FUNC(broken(").is_none());
}

fn click(a: &mut App, id: &str) {
    a.receive(&event("winc/click", json!({"page":"explore","id":id})));
}

fn closed_target(encoding: &str, n: usize) -> App {
    let mut a = ready();
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[]}}));
    a.graph.populate(
        None,
        Direction::In,
        vec![Hit {
            place: Place {
                path: r"D:\work\other.rs".into(),
                name: "external".into(),
                line: 2,
                column: 1,
            },
            encoded: Some((n, encoding.to_owned())),
        }],
        "server",
    );
    a.outbox.clear();
    a
}

#[test]
fn click_converts_unopened_unicode_columns_for_all_lsp_encodings() {
    for enc in ["utf-8", "utf-16", "utf-32"] {
        let prefix = "/*测🚀*/fn ";
        let mut a = closed_target(enc, units(prefix, enc));
        let id = format!("go-{}-1", a.epoch);
        click(&mut a, &id);
        assert_eq!(a.outbox.len(), 1);
        let req = query(&a, "winc/readFile");
        a.receive(
            &json!({"id":req,"result":{"text":format!("// header\r\n{prefix}external() {{}}")}}),
        );
        let opens: Vec<_> = a
            .outbox
            .iter()
            .filter(|m| m["method"] == "winc/openFile")
            .collect();
        assert_eq!(opens.len(), 1);
        assert_eq!(
            opens[0]["params"],
            json!({"path":r"D:\work\other.rs","line":2,
            "column":prefix.chars().count()+1,"view":"text"})
        );
        assert!(a.preview.is_none());
    }
}

#[test]
fn expired_diagram_and_superseded_reads_never_navigate() {
    let mut a = closed_target("utf-16", 3);
    let epoch = a.epoch;
    click(&mut a, &format!("go-{}-0", epoch - 1));
    assert!(a.outbox.is_empty());
    click(&mut a, &format!("go-{epoch}-1"));
    let request = query(&a, "winc/readFile");
    click(&mut a, &format!("go-{epoch}-root"));
    a.receive(&json!({"id":request,"result":{"text":"\nfn external(){}"}}));
    let opens: Vec<_> = a
        .outbox
        .iter()
        .filter(|m| m["method"] == "winc/openFile")
        .collect();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0]["params"]["path"], r"D:\work\main.rs");
}

#[test]
fn locked_new_buffer_keeps_branches_and_can_then_expand() {
    let mut a = closed_target("utf-16", 3);
    let epoch = a.epoch;
    click(&mut a, "lock");
    assert!(!a.graph.nodes[1].expandable(&a.docs));
    let mut p = snapshot("rust", r"D:\work\other.rs", "\nfn external(){ run(); }");
    p["document"] = json!(2);
    a.receive(&event("winc/documentOpened", p));
    a.active = Some((2, 2, 4));
    a.refresh();
    assert!(a.locked && a.graph.nodes[1].expandable(&a.docs));
    assert_eq!(a.epoch, epoch);
    click(&mut a, &format!("fold-{epoch}-1"));
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[{"name":"test","encoding":"utf-16"}]}}));
    assert_eq!(
        a.outbox.last().unwrap()["params"]["params"]["position"]["character"],
        3
    );
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
}

#[test]
fn panel_actions_have_labels_and_visible_states_in_both_languages() {
    fn buttons<'a>(
        nodes: &'a [Value],
        result: &mut std::collections::BTreeMap<&'a str, &'a Value>,
    ) {
        for node in nodes {
            if node["type"] == "button" {
                let id = node["id"].as_str().unwrap();
                assert!(result.insert(id, node).is_none(), "duplicate {id}");
                assert!(!node["text"].as_str().unwrap().trim().is_empty());
                let tab = id.starts_with("tab-") || id == "tags";
                if tab {
                    assert_eq!(node["primary"], id == "tab-calls");
                } else {
                    assert_ne!(node["primary"], true, "{id} primary");
                }
                if !tab && !matches!(id, "trace" | "reindex" | "lock" | "auto-preview") {
                    assert_eq!(node["compact"], true, "expected an icon for {id}");
                } else if !matches!(id, "lock" | "auto-preview") {
                    assert_eq!(node["compact"], false, "expected a label for {id}");
                }
                assert!(!node["tooltip"].as_str().unwrap().is_empty());
                if tab && node["icon"].is_null() {
                    continue;
                }
                let glyph = node["icon"].as_str().unwrap();
                assert!(
                    glyph.starts_with("winc:")
                        || std::path::Path::new("plugins/codescope")
                            .join(glyph)
                            .is_file(),
                    "{id}: {glyph}"
                );
            }
            if let Some(children) = node["children"].as_array() {
                buttons(children, result);
            }
        }
    }
    for tag in ["en-US", "zh-CN"] {
        let mut a = App::default();
        a.receive(&event("winc/initialize", json!({"locale":tag})));
        a.opened = true;
        a.index.root = Some(r"D:\work".into());
        a.index.authorized = true;
        a.index.scope = vec!["drivers".into()];
        a.docs.insert(1, doc("c", "int active(void) { return 0; }"));
        a.inspected_at = Some((1, 1, 5));
        a.graph.center = Some(location("active", 1));
        a.trail.visit(a.graph.center.as_ref().unwrap());
        for (width, mode) in [(594, "both"), (336, "incoming"), (400, "outgoing")] {
            a.width = width;
            click(&mut a, mode);
            let view = crate::ui::render(&a);
            let mut map = std::collections::BTreeMap::new();
            buttons(&view, &mut map);
            for id in [
                "refresh", "lock", "live", "layout", "branches", "defines", "scope", "reindex",
                "help", "history", "tags",
            ] {
                let b = map[id];
                assert!(b["icon"].is_string() || id == "tags" && width < 420, "{id}");
                assert!(!b["tooltip"].as_str().unwrap().is_empty(), "{id}");
            }
            for id in ["both", "incoming", "outgoing"] {
                assert_eq!(map[id]["subtle"] == false, mode == id);
            }
            assert!(serde_json::to_string(&view).unwrap().contains("drivers"));
        }
        for id in ["lock", "live", "layout", "history"] {
            click(&mut a, id);
        }
        let view = crate::ui::render(&a);
        let mut map = std::collections::BTreeMap::new();
        buttons(&view, &mut map);
        assert_eq!(map["lock"]["text"], a.lang.text("Unlock", "解除锁定"));
        assert_eq!(
            map["live"]["text"],
            a.lang.text("Stop following", "停止跟随")
        );
        assert_eq!(map["layout"]["text"], a.lang.text("Graph", "关系图"));
        assert_eq!(map["history"]["icon"], "winc:history");
        for id in ["live", "history", "lock", "layout"] {
            assert_eq!(map[id]["subtle"], false, "{id}");
        }
        assert_eq!(map["reset"]["icon"], "winc:delete");
        assert!(!a.index.busy());
    }
}

fn assert_spots(node: &Value) {
    let width = node["width"].as_i64().unwrap();
    let spots = node["hotspots"].as_array().unwrap();
    for (i, s) in spots.iter().enumerate() {
        let bounds = |v: &Value| ["x", "y", "w", "h"].map(|k| v[k].as_i64().unwrap());
        let [x, y, w, h] = bounds(s);
        assert!(
            x >= 0
                && y >= 0
                && w >= 24
                && h >= 24
                && x + w <= width
                && y + h <= node["height"].as_i64().unwrap()
        );
        for t in &spots[..i] {
            let [a, b, c, d] = bounds(t);
            assert!(
                x + w <= a || a + c <= x || y + h <= b || b + d <= y,
                "{s} overlaps {t}"
            );
        }
    }
}

#[test]
fn deep_graph_keeps_long_names_in_tips_and_actions_separate() {
    let mut a = ready();
    let full = "Demo_发送报文_ValidateAndForwardSignalToSecondaryController_Channel17";
    a.graph.center = Some(location(full, 2));
    for dir in BOTH {
        let mut parent = None;
        for depth in 1..=MAX_DEPTH {
            let place = location(&format!("{full}_{depth}"), 10 + depth);
            a.graph
                .populate(parent, dir, vec![Hit::local(place)], "test");
            let i = a.graph.nodes.len() - 1;
            let node = &mut a.graph.nodes[i];
            node.indexed = true;
            node.expanded = depth < MAX_DEPTH;
            node.sites = vec![location("run", 12345)];
            parent = Some(i);
        }
    }
    for width in [180, 256, 336, 391, 392, 567, 568, 594, 728, 1432, 2400] {
        a.width = width;
        for focus in [None, Some(Direction::In), Some(Direction::Out)] {
            a.focus = focus;
            for offset in [0, 4] {
                a.offsets = [offset; 2];
                let node = crate::diagram::render(&a, a.graph.center.as_ref().unwrap(), None);
                assert_spots(&node);
                let svg = node["source"].as_str().unwrap();
                if width <= 336 {
                    assert!(svg.contains('…') && !svg.contains(full));
                }
                assert!(svg.contains("12345"));
                let mut names = 0;
                for s in node["hotspots"].as_array().unwrap() {
                    if s["id"].as_str().unwrap().starts_with("go-") {
                        let tip = s["tooltip"].as_str().unwrap();
                        assert!(tip.starts_with(full) && tip.contains("main.rs:"));
                        names += 1;
                    }
                }
                assert!(names >= 5);
            }
        }
    }
    a.outbox.clear();
    let key = format!("fold-{}-0", a.epoch);
    click(&mut a, &key);
    assert!(!a.graph.nodes[0].expanded);
    click(&mut a, &key);
    assert!(a.graph.nodes[0].expanded);
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
}

#[test]
fn diagrams_bound_hotspots_escape_xml_and_page_large_groups() {
    let mut a = ready();
    let places = (1..=80)
        .map(|n| Hit::local(location(&format!("a<&>_函数_{n}"), n)))
        .collect();
    a.graph.populate(None, Direction::In, places, "test");
    for i in &a.graph.roots[0] {
        let node = &mut a.graph.nodes[*i];
        node.indexed = true;
        node.sites = vec![location("run", 1217)];
    }
    for width in [180, 300, 336, 567, 568, 594, 690, 1200] {
        a.receive(&event(
            "winc/pageResized",
            json!({"page":"explore","width":width}),
        ));
        let node = crate::diagram::render(&a, a.graph.center.as_ref().unwrap(), None);
        let svg = node["source"].as_str().unwrap();
        assert!(svg.contains("a&lt;&amp;&gt;"));
        assert!(svg.contains(":1217"));
        let spots = node["hotspots"].as_array().unwrap();
        for prefix in ["peek-", "site-", "fold-", "go-"] {
            assert!(
                spots
                    .iter()
                    .any(|s| s["id"].as_str().unwrap().starts_with(prefix))
            );
        }
        assert_spots(&node);
        let next = spots.iter().find(|s| s["tooltip"] == "Next group").unwrap();
        click(&mut a, next["id"].as_str().unwrap());
        assert_eq!(a.offsets[0], if width < 568 { 4 } else { 8 });
        let page = crate::diagram::render(&a, a.graph.center.as_ref().unwrap(), None);
        let previous = page["hotspots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tooltip"] == "Previous group")
            .unwrap();
        assert!(previous["w"].as_i64().unwrap() >= 24);
        click(&mut a, previous["id"].as_str().unwrap());
        assert_eq!(a.offsets, [0; 2]);
    }
}

fn sensor_graph() -> App {
    let mut a = ready();
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[]}}));
    a.graph = Graph::default();
    a.graph.center = Some(location("ProcessSensorCycle", 1));
    a.graph.populate(
        None,
        Direction::In,
        vec![Hit::local(location("RunMeasurementTask", 2))],
        "test",
    );
    let calls = (0..39)
        .map(|k| Hit::local(location(&format!("SampleChannelMeasurement_{k:02}"), k + 3)))
        .collect();
    a.graph.populate(None, Direction::Out, calls, "test");
    for (i, count) in [(1, 2), (5, 1)] {
        let children = (0..count)
            .map(|k| Hit::local(location(&format!("CheckSensor_{i}_{k}"), 60 + k)))
            .collect();
        a.graph.populate(Some(i), Direction::Out, children, "test");
        a.graph.nodes[i].expanded = true;
    }
    for node in &mut a.graph.nodes {
        node.indexed = true;
        node.sites = vec![location("sample", 12345)];
    }
    a.receive(&event(
        "winc/pageMoved",
        json!({"page":"explore", "width":684.9, "height":934.9}),
    ));
    click(&mut a, "lock");
    a
}

fn current_diagram(a: &App) -> Value {
    let graph = crate::ui::render(a)
        .into_iter()
        .find(|v| v["id"] == "relationships")
        .unwrap();
    assert_spots(&graph);
    graph
}

fn visible_cards(graph: &Value) -> Vec<usize> {
    graph["hotspots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| {
            let key = s["id"].as_str()?.strip_prefix("go-")?;
            key.split_once('-')?.1.parse().ok()
        })
        .collect()
}

#[test]
fn maximized_graph_uses_available_rows_and_wraps_the_whole_identifier() {
    let mut a = sensor_graph();
    assert_eq!((a.width, a.height), (684, 934));
    let split = current_diagram(&a);
    assert_eq!(visible_cards(&split).len(), 9);
    click(&mut a, "maximize-graph");
    let tall = current_diagram(&a);
    assert_eq!(tall["height"], 881 - 32);
    click(&mut a, "graph-file");
    assert_eq!(current_diagram(&a)["height"], 881);
    click(&mut a, "graph-file");
    let titles = visible_cards(&tall);
    assert_eq!(titles.len(), 15);
    assert_eq!(
        titles
            .iter()
            .filter(|i| a.graph.roots[1].contains(i))
            .count(),
        11
    );
    let source = tall["source"].as_str().unwrap();
    assert!(source.contains(">1/4</text>") && source.contains(">Measurement_00</text>"));
    assert!(source.contains(">Process</text>") && source.contains(">SensorCycle</text>"));
    a.receive(&event(
        "winc/pageResized",
        json!({"page":"explore","height":550}),
    ));
    let short = current_diagram(&a);
    assert_eq!(short["height"], 497 - 32);
    assert_eq!(visible_cards(&short).len(), 9);
    a.receive(&event(
        "winc/pageMoved",
        json!({"page":"explore","width":null,"height":null}),
    ));
    assert_eq!(current_diagram(&a), short);
    click(&mut a, "maximize-graph");
    assert_eq!(current_diagram(&a), split);
}

#[test]
fn maximized_graph_keeps_ancestors_and_visits_each_leaf_once() {
    let mut a = sensor_graph();
    // One branch spans several pages. It must reconnect to the center
    // on every continuation, even if none of its siblings is visible.
    let children = (0..24)
        .map(|n| Hit::local(location(&format!("Filter_{n}"), 90 + n)))
        .collect();
    a.graph.populate(Some(2), Direction::Out, children, "test");
    a.graph.nodes[2].expanded = true;
    click(&mut a, "maximize-graph");
    for width in [256, 336, 594, 684, 728, 1060] {
        a.width = width;
        a.offsets = [0; 2];
        let mut seen = std::collections::BTreeSet::new();
        let mut pages = vec![];
        loop {
            let graph = current_diagram(&a);
            let cards = visible_cards(&graph);
            for &i in &cards {
                let node = &a.graph.nodes[i];
                if let Some(parent) = node.parent {
                    assert!(cards.contains(&parent), "{width}: {i}");
                }
                if node.dir == Direction::Out && node.children.is_empty() {
                    assert!(seen.insert(i), "{width}: repeated leaf {i}");
                }
            }
            pages.push(cards);
            let Some(next) = graph["hotspots"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["tooltip"] == "Next group")
            else {
                break;
            };
            click(&mut a, next["id"].as_str().unwrap());
        }
        assert_eq!(seen.len(), 39 - 3 + 3 + 24);
        pages.pop();
        while let Some(expected) = pages.pop() {
            let graph = current_diagram(&a);
            let prev = graph["hotspots"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["tooltip"] == "Previous group")
                .unwrap();
            click(&mut a, prev["id"].as_str().unwrap());
            assert_eq!(visible_cards(&current_diagram(&a)), expected);
        }
    }
}

#[test]
fn preview_and_resize_keep_the_inspected_function_in_view() {
    let mut a = sensor_graph();
    click(&mut a, "maximize-graph");
    let tall = current_diagram(&a);
    let id = format!("peek-{}-11", a.epoch);
    click(&mut a, &id);
    let smaller = current_diagram(&a);
    assert!(smaller["height"].as_i64() < tall["height"].as_i64());
    assert!(visible_cards(&smaller).contains(&11));
    assert!(smaller["source"].as_str().unwrap().contains("#20ad99"));
    for (width, height) in [(256, 510), (336, 940), (728, 650), (1060, 1000)] {
        a.receive(&event(
            "winc/pageResized",
            json!({"page":"explore","width":width,"height":height}),
        ));
        assert!(visible_cards(&current_diagram(&a)).contains(&11));
    }
    click(&mut a, "maximize-graph");
    assert!(visible_cards(&current_diagram(&a)).contains(&11));
    assert!(a.locked && a.graph.nodes[1].expanded && a.graph.nodes[5].expanded);
    assert_eq!(a.preview_branch(), Some(11));
    assert!(a.previewing(Some(11)));
}

#[test]
fn maximized_hotspots_fit_both_directions_and_wrapped_toolbars() {
    let mut a = sensor_graph();
    click(&mut a, "maximize-graph");
    for width in [
        180, 256, 336, 391, 392, 567, 568, 585, 586, 594, 684, 728, 1060, 1200,
    ] {
        for height in [410, 670, 934, 1320, 4096] {
            a.width = width;
            a.height = height;
            for focus in [None, Some(Direction::In), Some(Direction::Out)] {
                a.focus = focus;
                let graph = current_diagram(&a);
                assert!(graph["height"].as_u64().unwrap() <= (height - 53) as u64);
                assert!(graph["hotspots"].as_array().unwrap().len() <= 1000);
                assert!(graph["source"].as_str().unwrap().contains("12345"));
            }
        }
    }
}

#[test]
fn static_wrappers_hide_private_definitions_and_their_callers() {
    for lang in ["c", "cpp"] {
        for storage in ["static", "STATIC", "STATIC_INLINE", "LOCAL_INLINE"] {
            let mut global = Doc::new(
                r"D:\work\public.c",
                lang,
                "int Read(){return 2;}\nvoid Caller(){Read(); Read();}".into(),
                1,
            );
            let mut private = Doc::new(
                r"D:\work\private.c",
                lang,
                format!(
                    "{storage} FUNC(int,CODE) Read(void){{return 1;}}\nvoid Local(){{Read();}}"
                ),
                1,
            );
            global.parse();
            private.parse();
            assert!(private.functions[0].file_local, "{storage} in {lang}");
            let docs = Docs::from([(1, global), (2, private)]);
            let index = crate::index::Index::default();
            let search = index.search(&docs);
            for id in [1, 2] {
                let [target, caller] = &docs[&id].functions[..] else {
                    panic!("bad fixture")
                };
                let callees = search.calls(&caller.place, false);
                let callers = search.calls(&target.place, true);
                assert_eq!(callees.len(), 1);
                assert_eq!(callers.len(), 1);
                assert_eq!(callers[0].place, caller.place);
                assert_eq!(callees[0].place, target.place);
                assert_eq!(callees[0].sites.len(), if id == 1 { 2 } else { 1 });
                assert_eq!(callees[0].sites, callers[0].sites);
                assert!(search.has_calls(&target.place, true));
                assert!(!search.has_calls(&target.place, false));
            }
        }
    }
}

#[test]
fn local_jump_supersedes_a_pending_editor_request_and_ignores_comments() {
    let mut a = App::default();
    let mut state = snapshot(
        "c",
        r"D:\work\main.c",
        "int Leaf(){return 1;}\nvoid Run(){ Leaf(); } // Leaf",
    );
    a.receive(&event("winc/documentOpened", state.clone()));
    let action = event("winc/action", json!({"action":"definition"}));
    a.receive(&action);
    let stale = query(&a, "winc/getEditor");
    a.receive(&action);
    let current = query(&a, "winc/getEditor");
    let point = json!({"line":2,"column":14});
    state["selections"] = json!([{"start":point,"end":point}]);
    a.receive(&json!({"id":stale,"result":state}));
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
    a.receive(&json!({"id":current,"result":state}));
    assert_eq!(a.outbox.last().unwrap()["params"]["line"], 1);
    assert_eq!(a.outbox.last().unwrap()["params"]["column"], 5);
    a.receive(&action);
    let req = query(&a, "winc/getEditor");
    let point = json!({"line":2,"column":27});
    state["selections"] = json!([{"start":point,"end":point}]);
    a.receive(&json!({"id":req,"result":state}));
    assert_eq!(a.outbox.last().unwrap()["method"], "winc/notify");
    assert_eq!(
        a.outbox
            .iter()
            .filter(|m| m["method"] == "winc/openFile")
            .count(),
        1
    );
}

#[test]
fn workspace_filter_rejects_backup_remote_and_external_buffers() {
    let mut app = App::default();
    for path in [
        r"C:\",
        r"\\host\share\folder",
        r"C:\work\..\other",
        "relative",
    ] {
        assert!(crate::index::local_root(&json!({"path":path})).is_none());
    }
    assert!(
        crate::index::local_root(&json!({"path":r"D:\work","remote":{"host":"example"}})).is_none()
    );
    app.receive(&event(
        "winc/initialize",
        json!({"workspace":{"path":r"D:\work"}}),
    ));
    for path in [
        r"D:\worker\outside.c",
        r"D:\work\Doc\_backup_old\file.c",
        r"D:\work\..\else\file.c",
    ] {
        app.receive(&event(
            "winc/documentOpened",
            snapshot("c", path, "int Bad(){return 0;}"),
        ));
        assert!(app.docs.is_empty());
    }
    app.receive(&event(
        "winc/documentOpened",
        snapshot("c", "d:/WORK/ok.c", "int Fine(){return 0;}"),
    ));
    assert_eq!(app.docs.len(), 1);
    assert!(app.outbox.is_empty() && app.wake_at().is_none());
    app.receive(&event("winc/pageOpened", json!({"page":"explore"})));
    let watch = query(&app, "winc/watchFiles");
    app.receive(&event("winc/workspaceChanged", json!({"path":r"D:\work"})));
    assert_eq!(query(&app, "winc/watchFiles"), watch);
    app.receive(&event(
        "winc/workspaceChanged",
        json!({"path":r"D:\another"}),
    ));
    app.receive(&json!({"id":watch,"result":{}}));
    assert!(
        app.docs.is_empty() && !app.index.busy() && !app.index.waiting && !app.index.authorized
    );
}

#[test]
fn winc_040_never_sends_open_file_even_if_the_channel_is_missing() {
    for version in ["0.4.0", "v0.4.0", "0.4.0+local"] {
        let mut app = App::default();
        app.receive(&event("winc/initialize", json!({"version":version})));
        app.receive(&event(
            "winc/documentOpened",
            snapshot("c", r"D:\work\a.c", "void Leaf(){}\nvoid Center(){Leaf();}"),
        ));
        app.opened = true;
        app.active = Some((1, 2, 7));
        app.refresh();
        let node = app.graph.roots[1][0];
        let epoch = app.epoch;
        for id in [
            format!("go-{epoch}-{node}"),
            format!("site-{epoch}-{node}"),
            format!("go-{epoch}-root"),
            "open".to_string(),
        ] {
            app.outbox.clear();
            click(&mut app, &id);
            assert!(app.outbox.iter().all(|m| m["method"] != "winc/openFile"));
            assert!(app.outbox.iter().any(|m| m["method"] == "winc/notify"));
            assert!(app.preview.is_some());
        }
    }
}

#[cfg(windows)]
#[test]
fn jump_rechecks_authorization_scope_and_the_current_file() {
    let root = std::env::current_dir().unwrap().join("demo");
    let file = root.join("src/motor.rs");
    let path = file.to_str().unwrap();
    let mut index = crate::index::Index::default();
    assert!(index.jump_path(path).is_none());
    index.set_root(Some(root.clone()));
    index.waiting = true;
    assert!(index.jump_path(path).is_none());
    index.waiting = false;
    index.denied = true;
    assert!(index.jump_path(path).is_none());
    index.denied = false;
    assert!(index.jump_path(path).is_none());
    index.authorized = true;
    assert_eq!(index.jump_path(path).as_ref(), Some(&file));
    for rejected in [
        "src/../../src/main.rs",
        "src/missing.c",
        "Cargo.toml",
        "src/motor.rs:stream.rs",
    ] {
        assert!(
            index
                .jump_path(root.join(rejected).to_str().unwrap())
                .is_none()
        );
    }
    index.set_root(Some(root.join("other")));
    assert!(index.jump_path(path).is_none());
}

#[test]
fn ambiguous_definition_does_not_pick_first_and_direct_recursion_is_bounded() {
    let mut a = App::default();
    for (id, file, text) in [
        (1, "app", "void Center(){ Center(); Leaf(); }"),
        (2, "dev", "void Leaf(){}"),
        (3, "sim", "void Leaf(){}"),
    ] {
        let mut s = snapshot("c", &format!(r"D:\work\{file}.c"), text);
        s["document"] = json!(id);
        a.receive(&event("winc/documentOpened", s));
    }
    a.opened = true;
    a.active = Some((1, 1, 7));
    a.refresh();
    let out = &a.graph.roots[1];
    assert_eq!(out.len(), 2);
    assert!(a.graph.nodes[out[0]].looped);
    let leaf = out[1];
    assert_eq!(a.graph.nodes[leaf].alternatives.len(), 2);
    let epoch = a.epoch;
    click(&mut a, &format!("go-{epoch}-{leaf}"));
    assert_eq!(a.chooser, Some((leaf, false)));
    assert!(a.outbox.iter().all(|m| m["method"] == "winc/render"));
    click(&mut a, &format!("choose-{epoch}-1"));
    assert!(
        a.outbox
            .iter()
            .any(|m| m["method"] == "winc/openFile" && m["params"]["path"] == r"D:\work\sim.c")
    );
}

#[test]
fn only_user_selected_top_level_folders_can_limit_the_manual_index() {
    use crate::index::valid_scope;
    assert!(valid_scope(&[]));
    assert!(valid_scope(&[
        "app".into(),
        "HAL".into(),
        "测试;目录".into()
    ]));
    assert!(!valid_scope(&["app".into(), "App".into()]));
    for invalid in [
        "",
        ".",
        "..",
        r"..\outside",
        r"C:\project",
        "a/b",
        "a:*",
        ".git",
        "build",
        "target",
        r"\\host",
    ] {
        assert!(!valid_scope(&[invalid.into()]), "{invalid}");
    }
}

#[test]
fn idle_editor_cannot_schedule_a_scan_or_a_timer() {
    let mut app = App::default();
    app.receive(&event(
        "winc/initialize",
        json!({"workspace":{"path":r"D:\work"}}),
    ));
    for method in [
        "winc/filesChanged",
        "winc/documentSaved",
        "winc/selectionChanged",
        "winc/click",
    ] {
        app.receive(&event(
            method,
            json!({"rescan":true,"document":1,"id":"reindex","path":r"D:\work\changed.c"}),
        ));
        app.tick();
        assert!(app.wake_at().is_none() && !app.index.busy() && app.outbox.is_empty());
    }
    app.receive(&event("winc/pageOpened", json!({"page":"explore"})));
    app.receive(&event("winc/pageClosed", json!({"tab":1})));
    app.receive(&json!({"id":1,"result":{}}));
    app.receive(&json!({"id":2,"result":{}}));
    assert!(app.wake_at().is_none() && !app.index.authorized && !app.index.complete);
}

#[test]
fn first_caret_detaches_even_when_the_dock_will_only_be_collapsed() {
    let mut a = App::default();
    a.receive(&event("winc/pageOpened", json!({"page":"explore"})));
    a.receive(&event("winc/selectionChanged", json!({"document":null})));
    assert!(
        a.outbox
            .iter()
            .any(|m| m["method"] == "winc/watchSelection" && m["params"]["enabled"] == false)
    );
    a.refresh();
    a.outbox.clear();
    a.receive(&event(
        "winc/selectionChanged",
        json!({"document":1,"revision":1,"selections":[{"end":{"line":1,"column":1}}]}),
    ));
    assert!(a.wake_at().is_none() && a.outbox.is_empty() && !a.live);
}

#[test]
fn legacy_header_punctuation_is_confined_to_comments() {
    let raw = b"/* ptr\x92s */\n# define P2VAR(t,c,p) c t p * // \xf6\n";
    let text = crate::source::source_text(raw.to_vec(), true).unwrap();
    let d = doc("c", &text);
    assert_eq!((d.macros[0].line, d.macros[0].column), (2, 10));
    assert!(crate::source::source_text(raw.to_vec(), false).is_none());
    for raw in [
        b"// \x00".as_slice(),
        b"/*\x92",
        b"// \x01\xfe",
        b"char *s=\"//\xff\";",
        b"#define A \x81",
        b"/* \x81 */ \xff",
    ] {
        assert!(crate::source::source_text(raw.to_vec(), true).is_none());
    }
}
#[test]
fn inspect_autosar_and_nested_macros_without_reading_files() {
    let header = "#define FUNC(r, code) r\n#define P2VAR(t, a, b) t *\n#define CREATE_CALLBACK(name) void name(void)\n#define MAX_TEMP 81U\n#define IS_HOT(t) ((t) > MAX_TEMP)\n#define OR_HOT(a,b) \\\n   (IS_HOT(a) || IS_HOT(b))\n";
    let code = "FUNC(void,CODE) Read(P2VAR(int,A,B) p){ OR_HOT(*p, read(2,3)); }\nCREATE_CALLBACK(on_change){ Read(0); }";
    for language in ["c", "cpp"] {
        let mut header = Doc::new(r"D:\work\cfg.h", "c", header.into(), 1);
        header.parse();
        assert_eq!(header.macros.len(), 6);
        let mut body = Doc::new(r"D:\work\read.c", language, code.into(), 1);
        body.parse();
        let docs = Docs::from([(1, body), (2, header)]);
        let index = crate::index::Index::default();
        for (line, name, expected) in [
            (1, "FUNC", "void"),
            (1, "P2VAR", "int *"),
            (1, "OR_HOT", "(((*p)>81U)||((read(2,3))>81U))"),
            (2, "CREATE_CALLBACK", "void on_change(void)"),
        ] {
            let col = docs[&1].line(line).find(name).unwrap() + 2;
            let view =
                crate::preproc::Inspector::inspect(&index, &docs, &docs[&1], line, col, None)
                    .unwrap_or_else(|| panic!("no view for {language} {name}"));
            assert_eq!(view.sites[0].column, 9);
            assert!(view.raw.starts_with(&format!("#define {name}")));
            assert!(!view.partial, "{view:?}");
            assert_eq!(
                view.expanded.unwrap().replace(' ', ""),
                expected.replace(' ', "")
            );
        }
        let calls = index
            .search(&docs)
            .calls(&docs[&1].functions[0].place, false);
        assert!(calls.iter().any(|r| r.is_macro && r.place.name == "OR_HOT"));
    }
}
#[test]
fn nested_macro_argument_prescan_respects_paste_and_stringification() {
    let code = "#define DUP(a) ((a)+(a))\n#define N 17\n#define JOIN(x,y) x##y\n#define XJOIN(x,y) JOIN(x,y)\n#define STR(x) #x\n#define XSTR(x) STR(x)\nint f(){ DUP(DUP(1)); JOIN(ADC,N); XJOIN(ADC,N); STR(N); XSTR(N); }";
    let mut d = Doc::new(r"D:\work\macros.c", "c", code.into(), 1);
    d.parse();
    let docs = Docs::from([(1, d)]);
    let d = &docs[&1];
    for (word, expected) in [
        ("DUP", "((((1)+(1)))+(((1)+(1))))"),
        ("JOIN", "ADCN"),
        ("XJOIN", "ADC17"),
        ("STR", "\"N\""),
        ("XSTR", "\"17\""),
    ] {
        let col = d.line(7).find(word).unwrap() + 1;
        let view = crate::preproc::Inspector::inspect(
            &crate::index::Index::default(),
            &docs,
            d,
            7,
            col,
            None,
        )
        .unwrap();
        assert!(!view.partial, "{word}");
        assert_eq!(view.expanded.unwrap().replace(' ', ""), expected, "{word}");
    }
}
#[test]
fn macro_ambiguity_recursion_and_unsaved_lines() {
    let text = "#define A B\n#define B A\n#define LOG(x) #x\n#define JOIN(x,y) x##y\nvoid test(){ A; LOG(x); JOIN(PA,L); }\n";
    let mut d = Doc::new(r"D:\work\read.c", "c", text.into(), 1);
    d.parse();
    let mut docs = Docs::from([(1, d)]);
    let index = crate::index::Index::default();
    let view = |docs: &Docs, name: &str, choice| {
        crate::preproc::Inspector::inspect(
            &index,
            docs,
            &docs[&1],
            5,
            docs[&1].line(5).find(name).unwrap() + 1,
            choice,
        )
        .unwrap()
    };
    assert!(view(&docs, "A", None).partial);
    assert_eq!(view(&docs, "LOG", None).expanded.unwrap(), "\"x\"");
    assert_eq!(view(&docs, "JOIN", None).expanded.unwrap(), "PAL");
    let mut other = Doc::new(r"D:\work\cfg.h", "c", "#define A 65535\n".into(), 1);
    other.parse();
    docs.insert(2, other);
    let both = view(&docs, "A", None);
    assert_eq!(both.sites.len(), 2);
    assert!(both.raw.is_empty());
    assert_eq!(view(&docs, "A", Some(1)).expanded.unwrap(), "65535");
    let d = docs.get_mut(&2).unwrap();
    d.change(&json!({"revision":2,"text":"#define A 1000\n"}))
        .unwrap();
    d.parse();
    assert_eq!(view(&docs, "A", Some(1)).expanded.unwrap(), "1000");
}
#[test]
fn three_valued_conditions_and_no_invented_build_flags() {
    use crate::preproc::{Branches, State::*};
    let data = "#define TARGET 2u\n#if defined(MCU) && (MCU == TARGET) && \\\n !defined(SIM)\nnormal\n#if !DEBUG\nrelease\n#else\ndebug\n#endif\n#elif MCU==3\nother\n#else\nfallback\n#endif\n";
    let b = Branches::analyze(data, "-DMCU=2; -USIM; DEBUG=0");
    assert_eq!(b.nearest(6), 5);
    assert_eq!(b.nearest(1), 2);
    assert_eq!(b.lines[3], On);
    assert_eq!(b.lines[5], On);
    assert_eq!(b.lines[7], Off);
    assert_eq!(b.lines[10], Off);
    assert_eq!(b.lines[12], Off);
    let b = Branches::analyze(data, "MCU=3");
    assert_eq!(b.lines[3], Off);
    assert_eq!(b.lines[10], On);
    let b = Branches::analyze(data, "");
    for i in [3, 5, 7, 10, 12] {
        assert_eq!(b.lines[i], Unknown);
    }
    let b = Branches::analyze(
        "/*\n#if 0\n*/\n#if 0 && UNKNOWN\n测🚀\n#else\nok\n#endif\n#undef TEST\n#ifdef TEST\noff\n#endif",
        "",
    );
    assert_eq!(b.guards, [4, 6, 10]);
    let d = doc(
        "c",
        "/*\n#if 0\n*/\n#if 0 && UNKNOWN\n测🚀\n#else\nok\n#endif\n#undef TEST\n#ifdef TEST\noff\n#endif",
    );
    assert_eq!(b.colors(&d, 21)["data"], json!([5, 1, 2, 0, 11, 1, 3, 0]));
    assert!(Branches::analyze("#if 0\ntext", "").malformed);
    assert!(crate::preproc::flags("OK=1; BAD!=").is_none());
}
#[test]
fn branch_numeric_precedence_and_limits() {
    use crate::preproc::{Branches, State::*};
    for (expression, expected) in [
        ("0x10UL >> 2 == 4 && (FLAGS & 4)", On),
        ("0 || 1 && 0", Off),
        ("1 / 0", Unknown),
        ("0b10 + 2 * 3 == 010", On),
        ("UNKNOWN(9)", Unknown),
        ("defined X && !defined(Y)", On),
        ("1<<999", Unknown),
    ] {
        let b = Branches::analyze(
            &format!("#if {expression}\ncode\n#endif"),
            "FLAGS=0x04;X;-UY",
        );
        assert_eq!(b.lines[1], expected, "{expression}");
    }
    assert_eq!(
        Branches::analyze(&format!("#if {}1\nx\n#endif", "!".repeat(4000)), "").lines[1],
        Unknown
    );
}

#[test]
fn parse_prototypes_without_changing_the_graph() {
    let text = r#"
extern void Start(void), End(void);
typedef int Callback(int);
int (*callback)(int);
void Process(void handler(int));
int *GetPointer(void);
STATIC FUNC(void, CODE) Check(
    P2VAR(uint8, AUTOMATIC, DATA) p);
/* void Comment(void); */
void Run(void) { Start(); }
"#;
    for lang in ["c", "cpp"] {
        let d = doc(lang, text);
        let names: Vec<_> = d
            .declarations
            .iter()
            .map(|d| d.place.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["Start", "End", "Process", "GetPointer", "Check"],
            "{lang}"
        );
        assert!(d.declarations.last().unwrap().file_local);
        assert_eq!(d.functions.len(), 1);
        assert_eq!(d.functions[0].calls[0].name, "Start");
    }
    let cpp = doc(
        "cpp",
        "class Motor { public: static void step(int n); int &get(); };",
    );
    assert_eq!(cpp.declarations.len(), 2);
    assert!(!cpp.declarations[0].file_local);
    assert_eq!(cpp.declarations[1].place.name, "get");
    assert!(
        doc("rust", "extern \"C\" { fn go(); }")
            .declarations
            .is_empty()
    );
}

#[test]
fn jump_prototypes_and_implementations_by_exact_location() {
    let mut source=Doc::new(r"D:\work\motor.c","c",
        "STATIC void Local(void);\nSTATIC void Local(void){}\nvoid Start(void){ Local(); Start(); }\n".into(),1);
    let mut header = Doc::new(
        r"D:\work\motor.h",
        "c",
        "extern void Local(void);\nextern void Start(void);\n".into(),
        1,
    );
    source.parse();
    header.parse();
    let mut docs = Docs::from([(1, source), (2, header)]);
    let index = crate::index::Index::default();
    let search = index.search(&docs);
    let local = &docs[&1].functions[0].place;
    let global = &docs[&1].functions[1];
    let local_decl = &docs[&1].declarations[0].place;
    let header_decl = &docs[&2].declarations[1].place;
    assert_eq!(search.navigation(local), (true, vec![local_decl.clone()]));
    assert_eq!(search.navigation(local_decl), (false, vec![local.clone()]));
    assert_eq!(
        search.navigation(&global.place),
        (true, vec![header_decl.clone()])
    );
    assert_eq!(
        search.navigation(header_decl),
        (false, vec![global.place.clone()])
    );
    assert_eq!(
        search.navigation(&global.calls[1]),
        (false, vec![global.place.clone()])
    );
    assert!(
        search
            .navigation(&docs[&2].declarations[0].place)
            .1
            .is_empty()
    );
    let old = global.place.clone();
    let header = docs.get_mut(&2).unwrap();
    header
        .change(&json!({"revision":2,"text":"void Other(void);"}))
        .unwrap();
    header.parse();
    assert_eq!(index.search(&docs).navigation(&old), (true, vec![]));
}

#[test]
fn navigation_resolves_globals_struct_types_and_members() {
    let header = Doc::new(
        r"D:\work\include\motor.h",
        "c",
        "typedef struct Motor { int value; int count; } Motor;\nextern int g_speed;\n".into(),
        1,
    );
    let mut source = Doc::new(
        r"D:\work\app\main.c",
        "c",
        "int g_speed = 0;\nstatic bool g_flag;\nMotor motor;\nvoid Run(void) { motor.value = g_speed; int local = g_flag; local += motor.count; Motor *ptr = &motor; ptr->count = 1; }\n"
            .into(),
        1,
    );
    source.parse();
    let mut header = header;
    header.parse();
    let docs = Docs::from([(1, source), (2, header)]);
    let index = crate::index::Index::default();
    let search = index.search(&docs);
    let at = |word: &str, occurrence: usize, path: &str| {
        let d = by_path(&docs, path).unwrap();
        let mut seen = 0;
        for (line, text) in d.text.lines().enumerate() {
            let mut from = 0;
            while let Some(col) = text[from..].find(word) {
                let column = from + col + 1;
                if seen == occurrence {
                    return Place {
                        path: path.into(),
                        name: word.into(),
                        line: line + 1,
                        column,
                    };
                }
                seen += 1;
                from += col + word.len();
            }
        }
        panic!("missing {word}");
    };
    let main = r"D:\work\app\main.c";
    let glob = at("g_speed", 1, main);
    assert_eq!(
        search.navigation(&glob),
        (
            false,
            vec![Place {
                path: main.into(),
                name: "g_speed".into(),
                line: 1,
                column: 5,
            }]
        )
    );
    let typ = at("Motor", 0, main);
    let defs = search.navigation(&typ).1;
    assert!(
        defs.iter()
            .any(|p| p.path.ends_with("motor.h") && p.name == "Motor" && p.line == 1),
        "{defs:?}"
    );
    let member = at("value", 0, main);
    let defs = search.navigation(&member).1;
    assert!(
        defs.iter()
            .any(|p| p.path.ends_with("motor.h") && p.name == "Motor.value" && p.line == 1),
        "{defs:?}"
    );
    let pointer_member = at("count", 1, main);
    let defs = search.navigation(&pointer_member).1;
    assert!(
        defs.iter()
            .any(|p| p.path.ends_with("motor.h") && p.name == "Motor.count" && p.line == 1),
        "{defs:?}"
    );
    let local_decl = at("local", 0, main);
    let local_use = at("local", 1, main);
    assert_eq!(search.navigation(&local_use).1, vec![local_decl]);
}

#[test]
fn navigation_resolves_external_global_struct_member() {
    let mut header = Doc::new(
        r"D:\work\include\types.h",
        "c",
        "typedef struct Foo { int member; } Foo;\nextern Foo global;\n".into(),
        1,
    );
    let mut source = Doc::new(
        r"D:\work\app\main.c",
        "c",
        "void Run(void) { global.member = 1; }\n".into(),
        1,
    );
    header.parse();
    source.parse();
    let docs = Docs::from([(1, source), (2, header)]);
    let index = crate::index::Index::default();
    let search = index.search(&docs);
    let at = Place {
        path: r"D:\work\app\main.c".into(),
        name: "member".into(),
        line: 1,
        column: 25,
    };
    let targets = search.navigation(&at).1;
    assert!(
        targets.iter().any(|p| p.name == "Foo.member"),
        "{targets:?}"
    );
}

#[test]
fn navigation_resolves_nested_members_across_files() {
    let mut header = Doc::new(
        r"D:\work\include\types.h",
        "c",
        "typedef struct Inner { int value; } Inner;\ntypedef struct Motor { int member; Inner inner; } Motor;\n".into(),
        1,
    );
    let mut source = Doc::new(
        r"D:\work\app\main.c",
        "c",
        "Motor motor;\nvoid Run(void) { motor.inner.value = 1; }\n".into(),
        1,
    );
    header.parse();
    source.parse();
    let docs = Docs::from([(1, source), (2, header)]);
    let index = crate::index::Index::default();
    let search = index.search(&docs);
    let at = Place {
        path: r"D:\work\app\main.c".into(),
        name: "value".into(),
        line: 2,
        column: 32,
    };
    let targets = search.navigation(&at).1;
    assert!(
        targets
            .iter()
            .any(|p| p.name == "Inner.value" && p.path.ends_with("types.h")),
        "{targets:?}"
    );
}

#[test]
fn ambiguous_definition_uses_panel_candidates_instead_of_top_picker() {
    let mut a = App::default();
    a.opened = true;
    let main_path = r"D:\work\main.c";
    let text = "void Run(void) { shared = 1; }\n";
    a.docs.insert(1, {
        let mut d = Doc::new(main_path, "c", text.into(), 1);
        d.parse();
        d
    });
    for (id, path) in [(2, r"D:\work\a.h"), (3, r"D:\work\b.h")] {
        let mut d = Doc::new(path, "c", "extern int shared;\n".into(), 1);
        d.parse();
        a.docs.insert(id, d);
    }
    a.receive(&event(
        "winc/action",
        json!({"action":"definition","context":{"target":"editor"}}),
    ));
    let request = query(&a, "winc/getEditor");
    let column = text.find("shared").unwrap() + 1;
    let mut state = snapshot("c", main_path, text);
    state["selections"] = json!([{
        "start":{"line":1,"column":column},
        "end":{"line":1,"column":column}
    }]);
    a.receive(&json!({"id":request,"result":state}));
    let pick = a.candidates.as_ref().expect("panel candidates");
    assert_eq!(pick.title, "Choose a definition");
    assert_eq!(pick.targets.len(), 2);
    let chosen = pick
        .targets
        .iter()
        .position(|p| p.path.ends_with("b.h"))
        .unwrap();
    let screen = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(screen.contains("\"id\":\"candidate-tree\""));
    assert!(!a.outbox.iter().any(|m| m["method"] == "winc/showPick"));
    a.receive(&event(
        "winc/click",
        json!({"page":"explore","id":"candidate-tree","item":chosen.to_string()}),
    ));
    assert!(a.candidates.is_none());
    let open = a
        .outbox
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/openFile")
        .unwrap();
    assert_eq!(open["params"]["path"], r"D:\work\b.h");
}

#[test]
fn shortcut_from_middle_end_and_selected_identifier_switches_only_function_names() {
    let mut app = App::default();
    let mut state = snapshot(
        "c",
        r"D:\workspace\test.c",
        "void Read(void);\n/*测🚀*/ void Read(void) {Read();}\nvoid Other(void) {}",
    );
    app.receive(&event("winc/documentOpened", state.clone()));
    for (line, start, end, expected) in [
        (2, 13, 13, 1),
        (2, 15, 15, 1),
        (2, 17, 17, 1),
        (2, 13, 17, 1),
        (1, 6, 6, 2),
        (2, 25, 25, 2),
        (3, 7, 7, 0),
    ] {
        state["selections"] =
            json!([{"start":{"line":line,"column":start},"end":{"line":line,"column":end}}]);
        app.receive(&event("winc/action", json!({"action":"definition"})));
        let id = query(&app, "winc/getEditor");
        app.receive(&json!({"id":id,"result":state}));
        let msg = app.outbox.last().unwrap();
        if expected == 0 {
            assert_eq!(msg["method"], "winc/notify");
        } else {
            assert_eq!(msg["method"], "winc/openFile", "{line} {start} {msg}");
            assert_eq!(msg["params"]["line"], expected, "{line} {start}");
        }
    }
}

#[test]
fn maximize_restore_preserves_graph_selection_and_preview() {
    use crate::app::Panel;
    let mut a = ready();
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[]}}));
    let epoch = a.epoch;
    a.width = 336;
    click(&mut a, "lock");
    click(&mut a, "history");
    click(&mut a, &format!("peek-{epoch}-0"));
    let view = |app: &App| serde_json::to_string(&crate::ui::render(app)).unwrap();
    let split = view(&a);
    for s in [
        "maximize-graph",
        "maximize-details",
        "preview-symbol",
        "relationships",
        "#d99b38",
        "#20ad99",
        "trail",
    ] {
        assert!(split.contains(s), "{s}");
    }
    click(&mut a, "maximize-graph");
    assert_eq!(a.panel, Panel::Graph);
    let graph = view(&a);
    assert!(graph.contains("restore.svg") && graph.contains("relationships"));
    assert!(
        !graph.contains("maximize-details")
            && !graph.contains("preview-symbol")
            && !graph.contains("\"trail\"")
    );
    click(&mut a, "maximize-graph");
    assert_eq!(split, view(&a));
    click(&mut a, "maximize-details");
    let details = view(&a);
    assert!(!details.contains("relationships") && !details.contains("maximize-graph"));
    assert!(
        details.contains("preview-symbol")
            && details.contains("tick")
            && details.contains("\"trail\"")
    );
    click(&mut a, "maximize-details");
    assert_eq!(split, view(&a));
    assert_eq!(a.epoch, epoch);
    assert!(a.locked);
    click(&mut a, "maximize-graph");
    click(&mut a, &format!("peek-{epoch}-root"));
    assert!(view(&a).contains("preview-symbol"));
    click(&mut a, "close");
    assert_eq!(a.panel, Panel::Graph);
    a.receive(&event("winc/workspaceChanged", json!({})));
    assert_eq!(a.panel, Panel::Split);
    assert!(a.preview.is_none());
}

#[test]
fn locked_cursor_observation_never_moves_the_pin() {
    let mut a = ready();
    let req = query(&a, "winc/lspServers");
    a.receive(&json!({"id":req,"result":{"servers":[]}}));
    let epoch = a.epoch;
    a.follow_call = true;
    click(&mut a, "lock");
    for (line, col, selection) in [(2, 5, Some(0)), (1, 4, None), (1, 13, Some(0))] {
        a.active = Some((1, line, col));
        a.refresh();
        assert_eq!(a.selected, selection);
        assert_eq!(a.graph.center.as_ref().unwrap().name, "run");
        assert_eq!(a.epoch, epoch);
    }
}

#[test]
fn folder_drafts_require_permission_and_are_scoped_to_the_picker() {
    let root = std::env::temp_dir().join(format!(
        "codescope-folders-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    for name in [
        "build",
        "target",
        ".git",
        "_backup_old",
        "测试;目录",
        "core",
    ] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    for i in 0..13 {
        std::fs::create_dir(root.join(format!("unit_{i:02}"))).unwrap();
    }
    let mut a = App::default();
    a.opened = true;
    a.index.set_root(Some(root.clone()));
    click(&mut a, "scope");
    assert!(a.folders.is_none());
    a.index.authorized = true;
    click(&mut a, "scope");
    let first = a.folders.as_ref().unwrap();
    assert_eq!(first.options.len(), 15);
    assert!(first.all && first.count() == 15);
    let stale = format!("folder-{}-0", first.generation);
    click(&mut a, "scope-clear");
    click(&mut a, "scope-apply");
    assert!(a.folders.is_some());
    click(&mut a, "scope-next");
    let page = a.folders.as_ref().unwrap();
    assert_eq!(page.page, 1);
    let i = page.options.iter().position(|s| s == "测试;目录").unwrap();
    let action = format!("pickfolder-{}-{i}", page.generation);
    click(&mut a, &action);
    click(&mut a, "scope-apply");
    assert_eq!(a.index.scope, ["测试;目录"]);
    assert!(!a.index.busy());
    click(&mut a, "scope");
    a.receive(&event(
        "winc/change",
        json!({"id":stale,"property":"value","value":true,"page":"explore"}),
    ));
    assert_eq!(a.folders.as_ref().unwrap().count(), 1);
    click(&mut a, "scope-clear");
    click(&mut a, "scope-cancel");
    assert_eq!(a.index.scope, ["测试;目录"]);
    click(&mut a, "scope");
    a.receive(&event("winc/workspaceChanged", json!({})));
    assert!(a.folders.is_none() && a.index.scope.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reader_outline_covers_types_constants_locals_and_length() {
    use crate::{
        index::browse::{Filter, outline},
        symbols::Kind,
    };
    let mut d = Doc::new(
        r"D:\work\ctrl.c",
        "c",
        concat!(
            "#define START 1\n",
            "typedef struct { int enabled; } Mode;\n",
            "enum State { Off, On };\n",
            "static Mode config, *active;\n",
            "const int MaxSize = 1;\n",
            "void (*handler)(int);\n",
            "int Step(int n);\n",
            "int Step(int n) {\n    int j=0;\n    return n+j;\n}\n"
        )
        .into(),
        1,
    );
    d.parse();
    let f = Filter::default();
    let data = outline(Some(&d), &f);
    let items: Vec<_> = data
        .rows
        .iter()
        .map(|r| (r.at.name.as_str(), r.kind))
        .collect();
    use Kind::*;
    assert_eq!(
        items,
        vec![
            ("START", Macro),
            ("Mode.enabled", Variable),
            ("Mode", Type),
            ("State", Type),
            ("Off", Constant),
            ("On", Constant),
            ("config", Variable),
            ("active", Variable),
            ("MaxSize", Constant),
            ("handler", Variable),
            ("Step", Declaration),
            ("Step", Function)
        ]
    );
    assert_eq!(data.rows.last().unwrap().lines, 4);
    assert_eq!(
        d.locals
            .iter()
            .map(|s| s.symbol.place.name.as_str())
            .collect::<Vec<_>>(),
        ["n", "j"]
    );
    assert_eq!(
        d.symbols
            .iter()
            .find(|s| s.place.name == "active")
            .unwrap()
            .ty
            .as_deref(),
        Some("Mode")
    );
    let f = Filter { sort: 2, ..f };
    assert_eq!(outline(Some(&d), &f).rows[0].at.name, "Step");
    d.change(&json!({"revision":2,"text":"int fresh;"}))
        .unwrap();
    d.parse();
    assert_eq!(d.symbols.len(), 1);
    assert_eq!(d.symbols[0].place.name, "fresh");
    assert!(d.locals.is_empty());
}
#[test]
fn reader_cpp_and_rust_shapes() {
    use crate::symbols::Kind;
    let cpp = doc(
        "cpp",
        "class Bus { public: void read(); }; using Alias = Bus; static Bus bus;",
    );
    assert!(
        cpp.symbols
            .iter()
            .any(|s| s.place.name == "Bus" && s.kind == Kind::Type)
    );
    assert!(
        cpp.symbols
            .iter()
            .any(|s| s.place.name == "Alias" && s.kind == Kind::Type)
    );
    assert!(
        cpp.symbols
            .iter()
            .any(|s| s.place.name == "bus" && s.file_local)
    );
    let rust = doc(
        "rust",
        "struct Unit {} enum Mode { Run } const LIMIT: u8=8; static RUN:bool=true; fn sample(u:Unit){let v:Unit=u;}",
    );
    for (name, kind) in [
        ("Unit", Kind::Type),
        ("Mode", Kind::Type),
        ("Run", Kind::Constant),
        ("LIMIT", Kind::Constant),
        ("RUN", Kind::Variable),
    ] {
        assert!(
            rust.symbols
                .iter()
                .any(|s| s.place.name == name && s.kind == kind),
            "{name}"
        );
    }
    assert_eq!(rust.locals.len(), 2);
}

#[test]
fn reader_automatic_context_prefers_lexical_scope_and_respects_pin() {
    let mut a = App::default();
    let text = "typedef struct {int state;} State;\nState state;\nvoid Run(void){\nint state=3;\n{ int state=8; state++; }\nstate++;\n}\nvoid Idle(void){ state.state++; }";
    a.opened = true;
    a.docs
        .insert(1, Doc::new(r"D:\work\driver.c", "c", text.into(), 1));
    a.active = Some((1, 3, 6));
    a.refresh();
    click(&mut a, "lock");
    click(&mut a, "auto-preview");
    assert!(a.reader.auto && a.live);
    for (line, col, expected) in [(5, 18, 5), (6, 2, 4), (8, 20, 2)] {
        a.active = Some((1, line, col));
        a.refresh();
        assert_eq!(a.preview.as_ref().unwrap().hit.place.line, expected);
        assert_eq!(a.graph.center.as_ref().unwrap().name, "Run");
    }
    click(&mut a, "preview-type");
    assert_eq!(a.preview.as_ref().unwrap().hit.place.line, 1);
    a.active = Some((1, 8, 26));
    a.refresh();
    let member = &a.preview.as_ref().unwrap().hit.place;
    assert_eq!(member.name, "State.state");
    assert_eq!(member.line, 1, "member must not resolve to global variable");
    click(&mut a, "auto-preview");
    assert!(!a.live);
}
#[test]
fn reader_stale_results_and_cursor_updates_do_not_open_files() {
    let mut a = App::default();
    a.opened = true;
    a.docs.insert(
        1,
        Doc::new(
            r"D:\work\driver.c",
            "c",
            "void Ping(void) {} \nvoid Pong(void) { Ping(); }".into(),
            1,
        ),
    );
    a.active = Some((1, 2, 7));
    a.refresh();
    click(&mut a, "outline");
    assert_eq!(a.reader.chosen, Some(1));
    let old = a.reader.item(1);
    a.receive(&event(
        "winc/input",
        json!({"page":"explore","id":"symbol-outline-query","value":"Ping("}),
    ));
    assert_eq!(a.reader.results.total, 1);
    a.receive(&event(
        "winc/click",
        json!({"page":"explore","id":"symbol-tree","item":old}),
    ));
    assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "Ping");
    assert_eq!(a.graph.center.as_ref().unwrap().name, "Ping");
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
    a.receive(&event(
        "winc/submit",
        json!({"page":"explore","id":"symbol-outline-query","value":"Ping("}),
    ));
    assert_eq!(
        a.outbox
            .iter()
            .filter(|m| m["method"] == "winc/openFile")
            .count(),
        1
    );
    assert!(!a.reader.visible());
}

#[test]
fn named_typedef_preview_and_outline_macro_follow_the_caret() {
    let mut a = App::default();
    a.opened = true;
    let source = "#define MAX 10\ntypedef struct Motor { int value; } Motor;\nMotor motor;\nvoid Run(void){ motor.value = MAX; }\n";
    a.docs
        .insert(1, Doc::new(r"D:\work\motor.c", "c", source.into(), 1));
    a.active = Some((1, 4, 18));
    a.refresh();
    click(&mut a, "auto-preview");
    assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "motor");
    assert_eq!(a.reader.ty.as_ref().unwrap().1.as_ref().unwrap().line, 2);
    click(&mut a, "outline");
    assert_eq!(
        a.reader
            .results
            .rows
            .iter()
            .filter(|r| r.at.name == "Motor")
            .count(),
        1
    );
    assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "motor");
    a.active = Some((1, 4, 32));
    a.refresh();
    assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "MAX");
    click(&mut a, "symbol-close");
    assert!(a.inspector.is_some() && a.preview.is_none());
}

#[test]
fn project_search_starts_with_current_file_and_shows_read_write_entry() {
    let mut a = App::default();
    a.lang = crate::locale::Lang::Zh;
    a.opened = true;
    let mut d = Doc::new(
        r"D:\work\main.c",
        "c",
        "int value;\nvoid Run(void){ value = 1; other(); }\nvoid other(void){}\n".into(),
        1,
    );
    d.parse();
    a.docs.insert(1, d);
    a.active = Some((1, 1, 7));
    a.refresh();
    click(&mut a, "symbols");
    assert_eq!(a.reader.mode, Some(View::Project));
    assert_eq!(a.reader.results.total, 3);
    assert!(
        a.reader
            .results
            .rows
            .iter()
            .all(|r| r.at.path == r"D:\work\main.c")
    );
    let screen = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(screen.contains("\"id\":\"references\""));
    assert!(screen.contains("变量读写"));
    assert!(screen.contains("当前文件符号"));
    assert!(!screen.contains("Showing the first 500"));
}

#[test]
fn selected_toggles_show_checked_state_and_glyph() {
    let mut a = App::default();
    a.opened = true;
    a.docs.insert(
        1,
        Doc::new(
            r"D:\work\main.c",
            "c",
            "int value;\nvoid Run(void){ value = 1; }\n".into(),
            1,
        ),
    );
    a.active = Some((1, 2, 19));
    a.refresh();
    click(&mut a, "auto-preview");
    click(&mut a, "lock");
    let screen = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(screen.contains("icons/context-on.svg"));
    assert!(screen.contains("icons/unpin-on.svg"));
    assert!(screen.contains("✓ "));
    assert!(screen.contains("\"id\":\"references\""));
}

#[test]
fn preview_read_write_reads_an_unopened_target_file() {
    let mut a = App::default();
    a.opened = true;
    let place = Place {
        path: r"D:\work\other.c".into(),
        name: "value".into(),
        line: 1,
        column: 5,
    };
    a.preview = Some(Preview::new(Hit::local(place), a.lang));
    click(&mut a, "preview-references");
    let request = query(&a, "winc/readFile");
    a.receive(&json!({"id":request,"result":{"text":"int value;\nvoid f(void){ value = 1; }\n"}}));
    assert!(a.research.due.is_some());
    assert_eq!(a.research.title, "value");
}

#[test]
fn browser_moves_through_cycles_and_discards_forward_on_new_visit() {
    let mut t = Trail::default();
    for i in [1, 2, 1] {
        t.visit(&location("f", i));
    }
    assert_eq!(t.step(false).unwrap().line, 2);
    assert_eq!(t.step(true).unwrap().line, 1);
    t.step(false);
    t.visit(&location("f", 3));
    assert!(t.step(true).is_none());
}

#[test]
fn graph_options_filter_and_stop_at_cycle() {
    let mut a = App::default();
    a.opened = true;
    a.active = Some((1, 3, 8));
    let d = doc(
        "c",
        "void child(){ main(); }\nvoid log_tx(){}\nvoid main(){ child(); log_tx(); unknown(); }",
    );
    a.docs.insert(1, d);
    a.refresh();
    click(&mut a, "graph-options");
    click(&mut a, "graph-levels");
    click(&mut a, "graph-resolved");
    a.receive(&event(
        "winc/submit",
        json!({"page":"explore","id":"exclude-names","value":"log*"}),
    ));
    let roots = &a.graph.roots[Direction::Out.slot()];
    assert_eq!(roots.len(), 1);
    let n = &a.graph.nodes[roots[0]];
    assert!(n.expanded);
    assert!(a.graph.nodes[n.children[0]].looped);
    click(&mut a, "graph-clear");
    assert_eq!(a.graph.roots[Direction::Out.slot()].len(), 3);
}

#[test]
fn graph_suppresses_external_libc_before_truncating_but_keeps_project_edges() {
    let code = format!(
        "#define assert(v) Check(v)\nstatic int abs(int v) {{ return v; }}\nvoid Run(){{ printf(); snprintf(); memcmp(); memcpy(); malloc(); free(); fopen(); sqrtf(); clock(); printf(); assert(0); abs(0); Printf(); my_memset(); {} }}",
        (0..77)
            .map(|i| format!(" Driver{i}();"))
            .collect::<String>()
    );
    let docs = Docs::from([(1, doc("c", &code))]);
    let index = crate::index::Index::default();
    let search = index.search(&docs);
    let center = &docs[&1].functions[1].place;
    let edges = search.graph_calls(center, false);
    assert_eq!(edges.len(), 81);
    assert_eq!(edges[0].place.name, "assert");
    assert!(edges[0].is_macro);
    assert_eq!(edges[1].place.name, "abs");
    assert!(!edges[1].unresolved);
    assert_eq!(edges[2].place.name, "Printf");
    assert_eq!(edges[3].place.name, "my_memset");
    assert_eq!(edges[80].place.name, "Driver76");
    assert_eq!(search.graph_calls(&edges[1].place, true)[0].place, *center);
    assert_eq!(search.calls(center, false)[0].sites.len(), 2);
}

#[test]
fn c_filter_is_consistent_across_nested_branches_and_list() {
    let mut a = App::default();
    a.opened = true;
    a.active = Some((1, 3, 6));
    a.docs.insert(1,doc("c",
        "void Leaf(){ memset(); }\nvoid Child(){ free(); Leaf(); }\nvoid Root(){ printf(); Child(); }"));
    a.refresh();
    click(&mut a, "graph-options");
    click(&mut a, "graph-levels");
    let nodes = &a.graph.nodes;
    assert_eq!(
        nodes
            .iter()
            .map(|n| n.hit.place.name.as_str())
            .collect::<Vec<_>>(),
        ["Child", "Leaf"]
    );
    assert!(
        !a.index
            .search(&a.docs)
            .has_calls(&nodes[1].hit.place, false)
    );
    click(&mut a, "layout");
    assert!(a.show_list);
    let list = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(list.contains("Child") && list.contains("Leaf"));
    assert!(!list.contains("printf") && !list.contains("free") && !list.contains("memset"));
    click(&mut a, "graph-clear");
    assert_eq!(a.graph.roots[Direction::Out.slot()].len(), 1);
}

#[test]
fn rust_and_c_have_distinct_external_names() {
    for (lang, code, expected) in [
        (
            "rust",
            "fn go(){ log(); abort(); driver(); }",
            vec!["log", "abort", "driver"],
        ),
        (
            "cpp",
            "void go(){ std::log(1); ::abort(); hw::log(1); q.remove(); remove(file); p->free(); driver(); }",
            vec!["log", "remove", "free", "driver"],
        ),
    ] {
        let docs = Docs::from([(1, doc(lang, code))]);
        let index = crate::index::Index::default();
        let calls = index
            .search(&docs)
            .graph_calls(&docs[&1].functions[0].place, false);
        assert!(calls.iter().all(|r| r.sites.len() == 1));
        assert_eq!(
            calls
                .iter()
                .map(|r| r.place.name.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn center_file_uses_pinned_definition_and_persists_across_filter_reset() {
    let mut a = App::default();
    a.opened = true;
    let filename = "power_communication_接口_long_definition_module.c";
    for (id, path, text) in [
        (1, filename, "\n\nvoid Monitor(void) {}"),
        (2, "other.c", "void Other(void) { Monitor(); }"),
    ] {
        a.docs.insert(
            id,
            Doc::new(&format!("D:/work/{path}"), "c", text.into(), 1),
        );
    }
    a.active = Some((1, 3, 7));
    a.refresh();
    click(&mut a, "lock");
    a.active = Some((2, 1, 8));
    a.refresh();
    let epoch = a.epoch;
    let location = |a: &App| {
        crate::ui::render(a)
            .into_iter()
            .find(|v| v["id"] == "center-file")
    };
    for width in [256, 336, 684] {
        a.width = width;
        let bar = location(&a).unwrap();
        assert_eq!(bar["tooltip"], format!("D:/work/{filename}:3"));
        assert!(bar["spans"][1]["text"].as_str().unwrap().ends_with(".c"));
        assert_eq!(bar["spans"][2]["text"], "  ·  L3");
        assert_eq!(bar["spans"][1]["link"], format!("loc-{epoch}-root"));
        click(&mut a, "graph-file");
        assert!(location(&a).is_none());
        assert!(
            !current_diagram(&a)["source"]
                .as_str()
                .unwrap()
                .contains("module.c")
        );
        click(&mut a, "graph-file");
        assert_eq!(a.epoch, epoch);
    }
    click(&mut a, "layout");
    click(&mut a, "graph-file");
    click(&mut a, "graph-clear");
    assert!(location(&a).is_none());
    let saved = serde_json::to_value(&a.options).unwrap();
    assert_eq!(saved["hide_center_file"], true);
    let mut old = saved;
    old.as_object_mut().unwrap().remove("hide_center_file");
    assert!(
        !serde_json::from_value::<crate::app::GraphOptions>(old)
            .unwrap()
            .hide_center_file
    );
}
#[test]
fn global_actions_keep_direct_edges_then_walk_past_default_depth_with_filters_and_cycles() {
    let mut a = App::default();
    a.opened = true;
    a.docs.insert(1, Doc::new("D:/work/main.c","c",
        "void Center(){ A(); A(); Ignore(); printf(\"hi\"); }\nvoid A(){ B(); Center(); }\nvoid B(){ C(); }\nvoid C(){ D(); }\nvoid D(){}\nvoid Ignore(){}\nvoid Parent(){ Center(); }\nvoid Start(){ Parent(); }".into(),1));
    a.active = Some((1, 1, 7));
    a.options.exclude = "Ignore".into();
    a.refresh();
    click(&mut a, "outgoing");
    let center = a.graph.center.clone();
    let epoch = a.epoch;
    click(&mut a, "collapse-all");
    let panel = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(panel.contains("reopen-graph") && panel.contains("relationships"));
    let folded = current_diagram(&a);
    assert_eq!(visible_cards(&folded), a.graph.roots[Direction::Out.slot()]);
    let spots = folded["hotspots"].as_array().unwrap();
    assert_eq!(
        spots
            .iter()
            .filter(|s| s["contextMenu"] == true)
            .map(|s| s["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["close-graph", "reopen-graph"]
    );
    click(&mut a, "reopen-graph");
    assert_eq!(a.options.levels, 0);
    let view = current_diagram(&a);
    let mut visible = visible_cards(&view)
        .iter()
        .map(|&i| a.graph.nodes[i].hit.place.name.as_str())
        .collect::<Vec<_>>();
    visible.sort_unstable();
    assert_eq!(visible, ["A", "B", "C", "Center", "D"]);
    assert!(a.graph.nodes.iter().any(|n| n.looped && !n.expanded));
    assert!(
        a.graph
            .nodes
            .iter()
            .all(|n| n.dir != Direction::In || !n.expanded)
    );
    assert_eq!(a.graph.center, center);
    assert_eq!(a.epoch, epoch);
    let size = a.graph.nodes.len();
    click(&mut a, "collapse-all");
    assert!(a.graph.nodes.iter().all(|n| !n.expanded));
    click(&mut a, "expand-all");
    assert_eq!(a.graph.nodes.len(), size);
    assert_eq!(current_diagram(&a), view);
    click(&mut a, "both");
    click(&mut a, "expand-all");
    assert!(a.graph.nodes.iter().any(|n| n.hit.place.name == "Start"));
    click(&mut a, "call-sites");
    assert_eq!(a.research.visible(), 2);
    let rows = &a.research.result.rows;
    assert_eq!((rows[0].place.column, rows[1].place.column), (16, 21));
    assert!(
        rows.iter()
            .all(|r| r.place.name == "A" && r.excerpt.contains("A(); A();"))
    );
    let jump = format!("reference-{}-1", a.research.stamp);
    click(&mut a, "report-close");
    click(&mut a, &jump);
    assert!(!a.outbox.iter().any(|m| m["method"] == "winc/openFile"));
}
#[test]
fn pinned_refresh_keeps_manual_depth_and_both_first_level_sides_in_list_and_graph() {
    let mut a = App::default();
    a.opened = true;
    a.subscribed = true;
    a.width = 624;
    a.height = 950;
    a.docs.insert(1, Doc::new("D:/work/control.c","c",
        "void Run(){ First(); Second(); }\nvoid Task(){ Run(); }\nvoid Button(){ Run(); }\nvoid First(){ Setup(); }\nvoid Second(){ Wake(); }\nvoid Setup(){ Write(); }\nvoid Write(){}\nvoid Wake(){}".into(), 1));
    a.active = Some((1, 1, 6));
    a.options.levels = 1;
    a.refresh();
    click(&mut a, "lock");
    let cards = |a: &App| {
        let mut names = visible_cards(&current_diagram(a))
            .into_iter()
            .map(|i| a.graph.nodes[i].hit.place.name.clone())
            .collect::<Vec<_>>();
        names.sort_unstable();
        names
    };
    let direct = ["Button", "First", "Second", "Task"];
    assert_eq!(
        cards(&a),
        ["Button", "First", "Second", "Setup", "Task", "Wake"]
    );
    click(&mut a, "close-graph");
    click(&mut a, "refresh");
    assert_eq!(cards(&a), direct);
    click(&mut a, "layout");
    let view = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(
        view.contains("Task")
            && view.contains("Button")
            && view.contains("First")
            && view.contains("Second")
            && !view.contains("Setup")
    );
    click(&mut a, "layout");
    let first = a.graph.roots[1][0];
    let key = format!("fold-{}-{first}", a.epoch);
    click(&mut a, &key);
    click(&mut a, "refresh");
    assert_eq!(cards(&a), ["Button", "First", "Second", "Setup", "Task"]);
    click(&mut a, "expand-all");
    let full = [
        "Button", "First", "Second", "Setup", "Task", "Wake", "Write",
    ];
    assert_eq!(cards(&a), full);
    a.active = Some((1, 7, 6));
    click(&mut a, "refresh");
    assert_eq!(cards(&a), full);
    assert_eq!(a.graph.nodes[a.selected.unwrap()].hit.place.name, "Write");
    click(&mut a, "collapse-all");
    assert_eq!(cards(&a), direct);
    click(&mut a, "lock");
    a.active = Some((1, 4, 6));
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "First");
    assert_eq!(cards(&a), ["Button", "Run", "Setup", "Task", "Write"]);
}

#[test]
fn pinned_snapshot_survives_a_jump_and_is_released_on_unlock() {
    let mut a = App::default();
    a.opened = true;
    a.live = true;
    let select = |a: &mut App, id: u64, file: &str, body: &str| {
        let mut p = snapshot("c", file, body);
        p["document"] = json!(id);
        p["selections"] = json!([{"end":{"line":1,"column":6}}]);
        a.receive(&event("winc/selectionChanged", p.clone()));
        a.refresh();
        let req = query(a, "winc/getEditor");
        a.receive(&json!({"id":req,"result":p}));
    };
    select(
        &mut a,
        1,
        r"\\?\D:\work\buffer.c",
        "void Root(){ Mid(); }\nvoid Mid(){ Leaf(); }\nvoid Leaf(){}",
    );
    click(&mut a, "lock");
    let fold = format!("fold-{}-0", a.epoch);
    click(&mut a, &fold);
    assert_eq!(a.graph.nodes[1].hit.place.name, "Leaf");
    for id in [2, 3] {
        select(
            &mut a,
            id,
            &format!("D:/work/other{id}.c"),
            "void Other(){}",
        );
        assert!(a.locked && a.graph.nodes[0].expanded);
        assert_eq!(a.graph.center.as_ref().unwrap().name, "Root");
        assert_eq!(a.docs.keys().copied().collect::<Vec<_>>(), [1, id]);
    }
    click(&mut a, "lock");
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "Other");
    assert_eq!(a.docs.keys().copied().collect::<Vec<_>>(), [3]);
    assert!(a.graph.nodes.is_empty());
}

#[test]
fn locked_jump_on_a_later_page_keeps_the_same_visible_branch() {
    let mut a = App::default();
    a.opened = true;
    a.subscribed = true;
    a.width = 624;
    a.height = 650;
    let calls = (0..28).map(|i| format!("Do{i}();")).collect::<String>();
    let defs = (0..28)
        .map(|i| format!("void Do{i}(){{ Leaf{i}(); }}\nvoid Leaf{i}(){{}}\n"))
        .collect::<String>();
    a.docs.insert(
        1,
        Doc::new(
            "D:/work/main.c",
            "c",
            format!("void Run(){{ {calls} }}\n{defs}"),
            1,
        ),
    );
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "lock");
    click(&mut a, "maximize-graph");
    let next = current_diagram(&a)["hotspots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["tooltip"] == "Next group")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    click(&mut a, &next);
    let first = visible_cards(&current_diagram(&a))[0];
    assert!(first > 0);
    let fold = format!("fold-{}-{first}", a.epoch);
    click(&mut a, &fold);
    let child = a.graph.nodes[first].children[0];
    let jump = format!("go-{}-{child}", a.epoch);
    click(&mut a, &jump);
    let before = visible_cards(&current_diagram(&a));
    assert!(before.contains(&child));
    let place = &a.graph.nodes[child].hit.place;
    a.active = Some((1, place.line, place.column));
    click(&mut a, "refresh");
    assert_eq!(visible_cards(&current_diagram(&a)), before);
    assert_eq!(a.selected, Some(child));
    assert!(a.graph.nodes[first].expanded);
}

#[test]
fn expand_all_visits_deep_calls_and_stops_at_the_graph_limit() {
    let mut a = App::default();
    a.opened = true;
    let code = (0..MAX_DEPTH + 3)
        .map(|i| format!("void step{i}(){{ step{}(); }}\n", i + 1))
        .collect();
    a.docs.insert(1, Doc::new("D:/work/deep.c", "c", code, 1));
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "expand-all");
    assert_eq!(a.graph.nodes.len(), MAX_DEPTH);
    let leaf = a.graph.nodes.last().unwrap();
    assert_eq!(leaf.depth, MAX_DEPTH);
    assert!(!leaf.expandable(&a.docs));
    click(&mut a, "close-graph");
    assert_eq!(visible_cards(&current_diagram(&a)).len(), 1);
}

#[test]
fn expanding_large_graph_yields_and_collapse_interrupts_it() {
    let mut a = App::default();
    a.opened = true;
    let mut code = "void Center(){".to_owned();
    for i in 0..60 {
        code.push_str(&format!("f{i}();"));
    }
    code.push_str("}\n");
    for i in 0..60 {
        code.push_str(&format!("void f{i}(){{ Leaf(); }}\n"));
    }
    code.push_str("void Leaf(){}");
    a.docs.insert(1, Doc::new("D:/work/large.c", "c", code, 1));
    a.active = Some((1, 1, 7));
    a.refresh();
    click(&mut a, "expand-all");
    assert!(a.graph.expanding.is_some());
    assert!(a.graph.nodes.len() <= 72);
    click(&mut a, "collapse-all");
    assert!(a.graph.expanding.is_none());
    assert_eq!(a.graph.roots[1].len(), 60);
    assert!(a.graph.nodes.iter().all(|n| !n.expanded));
    click(&mut a, "expand-all");
    for _ in 0..12 {
        if let Some((i, _)) = a.graph.expanding {
            a.graph.expanding = Some((i, std::time::Instant::now()));
            a.tick();
        }
    }
    assert!(a.graph.expanding.is_none());
    assert_eq!(a.graph.nodes.len(), 120);
    assert_eq!(a.graph.nodes.iter().filter(|n| n.expanded).count(), 60);
}
#[test]
fn preview_candidates_switch_in_place_and_reject_stale_rows() {
    let mut a = App::default();
    a.opened = true;
    for (id, file, text) in [
        (1, "main", "void Run(){ CLI_write(); }"),
        (2, "board", "void CLI_write(){Fast();}"),
        (3, "test", "void CLI_write(){Mock();}"),
    ] {
        a.docs.insert(
            id,
            Doc::new(&format!("D:/work/{file}.c"), "c", text.into(), 1),
        );
    }
    a.active = Some((1, 1, 7));
    a.refresh();
    click(&mut a, "lock");
    a.active = Some((1, 1, 15));
    click(&mut a, "auto-preview");
    let choices = a.reader.ambiguous.as_ref().unwrap();
    assert_eq!(choices.targets.len(), 2);
    let stamp = choices.stamp;
    assert!(a.preview.is_none());
    for (i, file) in [(0, "board.c"), (1, "test.c")] {
        a.receive(&event(
            "winc/click",
            json!({"page":"explore","id":"preview-choices","item":format!("{stamp}-{i}")}),
        ));
        assert_eq!(a.preview.as_ref().unwrap().hit.place.file(), file);
        assert_eq!(a.reader.ambiguous.as_ref().unwrap().selected, Some(i));
        assert_eq!(a.graph.center.as_ref().unwrap().name, "Run");
    }
    click(&mut a, "close");
    a.receive(&event(
        "winc/click",
        json!({"page":"explore","id":"preview-choices","item":format!("{stamp}-0")}),
    ));
    assert!(a.preview.is_none() && a.reader.ambiguous.is_none());
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
}

fn preview_links(a: &App) -> Vec<(String, String)> {
    fn collect(v: &Value, links: &mut Vec<(String, String)>) {
        if let Some(id) = v
            .get("link")
            .and_then(Value::as_str)
            .filter(|s| s.starts_with("src-"))
        {
            links.push((v["text"].as_str().unwrap().into(), id.into()));
        }
        match v {
            Value::Array(v) => v.iter().for_each(|x| collect(x, links)),
            Value::Object(v) => v.values().for_each(|x| collect(x, links)),
            _ => (),
        }
    }
    let mut links = vec![];
    collect(&Value::Array(crate::ui::render(a)), &mut links);
    links
}

fn preview_app(text: &str) -> App {
    let mut app = App::default();
    app.opened = true;
    app.subscribed = true;
    app.docs
        .insert(1, Doc::new("D:/work/main.c", "c", text.into(), 1));
    let at = text.find("Run(").unwrap();
    let line = app.docs[&1].line_number(at);
    app.active = Some((
        1,
        line,
        text[app.docs[&1].lines[line - 1]..at].chars().count() + 1,
    ));
    app.refresh();
    click(&mut app, "lock");
    eye(&mut app, "root");
    app.outbox.clear();
    app
}

#[test]
fn preview_links_bind_each_occurrence_without_linking_comments_literals_or_keywords() {
    let text = concat!(
        "void Run(int v) {\r\n",
        "\t/*测🚀*/int n = v;\r\n",
        "\t{ int n = 0; n += v; }\r\n",
        "\tmemset((void *)&n, 0, sizeof(n)); // n\r\n",
        "\tconst char *s = \"n memset v\"; /* n\r\n",
        "\tmemset(n); */\r\n",
        "}\r\n"
    );
    let mut a = preview_app(text);
    let links = preview_links(&a);
    let words: Vec<_> = links.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(
        words,
        ["Run", "v", "n", "v", "n", "n", "v", "memset", "n", "n", "s"]
    );
    assert_ne!(links[8].1, links[9].1);
    assert!(preview_rendered_lines(&a)[3].ends_with("    memset((void *)&n, 0, sizeof(n)); // n"));
    let center = a.graph.center.clone();
    for (i, line, column) in [
        (0, 1, 6),
        (3, 1, 14),
        (5, 3, 8),
        (6, 1, 14),
        (7, 4, 2),
        (8, 2, 12),
        (9, 2, 12),
    ] {
        a.outbox.clear();
        click(&mut a, &links[i].1);
        let open: Vec<_> = a
            .outbox
            .iter()
            .filter(|m| m["method"] == "winc/openFile")
            .collect();
        assert_eq!(open.len(), 1, "{}", links[i].0);
        assert_eq!(
            open[0]["params"],
            json!({"path":"D:/work/main.c","view":"text","line":line,"column":column}),
            "{}",
            links[i].0
        );
        assert_eq!(
            a.outbox.iter().any(|m| m["method"] == "winc/notify"),
            i == 7
        );
        assert_eq!(a.graph.center, center);
        assert!(a.locked && a.previewing(None));
    }
}

#[test]
fn preview_links_only_accept_live_visible_syntax_ranges() {
    let text = format!(
        "int hidden;\n\n\n/*{}*/ void Run() {{\tint n; n++; }}\n",
        "测".repeat(150)
    );
    let mut a = preview_app(&text);
    let links = preview_links(&a);
    assert_eq!(
        links.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
        ["Run", "n", "n"]
    );
    let stamp = a.preview_id;
    assert!(a.preview.as_ref().unwrap().snippet.contains('…'));
    for bad in [
        text.find("hidden").unwrap(),
        text.find("测").unwrap(),
        text.find("n++").unwrap() + 1,
        usize::MAX,
    ] {
        click(&mut a, &format!("src-{stamp}-{bad}"));
    }
    assert!(a.outbox.is_empty());
    click(&mut a, &links[2].1);
    let opened = a
        .outbox
        .iter()
        .find(|m| m["method"] == "winc/openFile")
        .unwrap();
    let col = text
        .lines()
        .nth(3)
        .unwrap()
        .split("n;")
        .next()
        .unwrap()
        .chars()
        .count()
        + 1;
    assert_eq!(opened["params"]["column"], col);
    eye(&mut a, "root");
    eye(&mut a, "root");
    a.outbox.clear();
    click(&mut a, &links[2].1);
    assert!(a.outbox.is_empty());
    let new_link = preview_links(&a).pop().unwrap().1;
    a.docs
        .get_mut(&1)
        .unwrap()
        .change(&json!({"revision":2,"text":"void Run(){ int stale; }"}))
        .unwrap();
    click(&mut a, &new_link);
    assert!(preview_links(&a).is_empty());
    assert!(a.outbox.iter().all(|m| m["method"] != "winc/openFile"));
}

#[test]
fn preview_unknown_member_does_not_use_unrelated_global_or_field() {
    let mut a = preview_app(
        "struct Wrong { int number; };\nint number;\nvoid Run(Unknown *p) {\n p->number = 0;\n}",
    );
    let link = preview_links(&a).pop().unwrap();
    assert_eq!(link.0, "number");
    click(&mut a, &link.1);
    let msg = a
        .outbox
        .iter()
        .find(|m| m["method"] == "winc/openFile")
        .unwrap();
    assert_eq!(msg["params"]["line"], 4);
    assert_eq!(msg["params"]["column"], 5);
}

#[test]
fn preview_links_fit_winc_message_budget_with_four_hundred_dense_lines() {
    let text = format!(
        "void Run(int x) {{\n{}}}",
        format!("{}x;\n", "x+".repeat(59)).repeat(400)
    );
    let mut app = preview_app(&text);
    app.width = 256;
    assert_eq!(preview_links(&app).len(), 2 + 399 * 60);
    let last = preview_links(&app).pop().unwrap().1;
    click(&mut app, &last);
    assert_eq!(
        app.preview
            .as_ref()
            .unwrap()
            .selection
            .as_ref()
            .unwrap()
            .matches
            .len(),
        1 + 399 * 60
    );
    app.render();
    assert!(
        serde_json::to_vec(app.outbox.last().unwrap())
            .unwrap()
            .len()
            < 4 << 20
    );
}

fn preview_fixture() -> App {
    let mut a = App::default();
    a.opened = true;
    a.width = 624;
    a.height = 950;
    a.subscribed = true;
    a.docs.insert(
        1,
        Doc::new(
            "D:/work/ctrl.c",
            "c",
            "void Run(){ First(); Second(); }\nvoid Task(){ Run(); }\n".into(),
            1,
        ),
    );
    a.docs.insert(2, Doc::new("D:/work/board.c", "c",
        "void First(){ Shared(); Shared(); }\nvoid Second(){ Shared(); }\nvoid Shared(){ Run(); }\n".into(), 1));
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "lock");
    click(&mut a, "outgoing");
    click(&mut a, "expand-all");
    a
}
fn eye(a: &mut App, key: impl std::fmt::Display) {
    let id = format!("peek-{}-{key}", a.epoch);
    click(a, &id);
}
fn lit_eyes(a: &App) -> Vec<String> {
    current_diagram(a)["hotspots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["tooltip"]
                .as_str()
                .is_some_and(|t| t.starts_with("Close preview · "))
        })
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect()
}
#[test]
fn eyes_distinguish_duplicate_paths_center_and_recursion_and_toggle_off() {
    let mut a = preview_fixture();
    let first = a.graph.roots[1][0];
    let second = a.graph.roots[1][1];
    let left = a.graph.nodes[first].children[0];
    let right = a.graph.nodes[second].children[0];
    let recur = a.graph.nodes[left].children[0];
    assert!(a.graph.nodes[recur].looped);
    assert!(lit_eyes(&a).is_empty());
    for i in [left, right, recur] {
        eye(&mut a, i);
        assert_eq!(lit_eyes(&a), [format!("peek-{}-{i}", a.epoch)]);
        assert!(a.previewing(Some(i)) && !a.previewing(None));
        assert_eq!(
            a.preview.as_ref().unwrap().hit.place,
            a.graph.nodes[i].hit.place
        );
        assert_eq!(a.selected, None);
    }
    eye(&mut a, "root");
    assert_eq!(lit_eyes(&a), [format!("peek-{}-root", a.epoch)]);
    assert!(a.previewing(None) && a.locked);
    eye(&mut a, "root");
    assert!(a.preview.is_none() && lit_eyes(&a).is_empty());
    eye(&mut a, right);
    click(&mut a, "layout");
    let view = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert_eq!(view.matches("icons/preview-on.svg").count(), 1);
    click(&mut a, "close");
    click(&mut a, "layout");
    assert!(lit_eyes(&a).is_empty());
    assert!(a.locked && a.graph.nodes[first].expanded && a.graph.nodes[second].expanded);
}
#[test]
fn preview_steps_through_same_line_calls_rejects_old_buttons_and_leaves_cursor() {
    let mut a = preview_fixture();
    let first = a.graph.roots[1][0];
    let shared = a.graph.nodes[first].children[0];
    let node = &a.graph.nodes[shared];
    let mut places = node.sites.clone();
    assert_eq!(places.len(), 2);
    assert_ne!(places[0].column, places[1].column);
    places.push(node.hit.place.clone());
    eye(&mut a, shared);
    let obsolete = format!("preview-site-{}", a.preview_id);
    let active = a.active;
    for expected in places {
        let button = format!("preview-site-{}", a.preview_id);
        assert!(
            serde_json::to_string(&crate::ui::render(&a))
                .unwrap()
                .contains(&button)
        );
        click(&mut a, &button);
        click(&mut a, &obsolete);
        assert_eq!(a.preview.as_ref().unwrap().hit.place, expected);
        assert_eq!(a.preview_branch(), Some(shared));
        assert_eq!(a.active, active);
        assert!(a.locked);
    }
    assert!(!a.outbox.iter().any(|m| m["method"] == "winc/openFile"));
    let button = format!("preview-site-{}", a.preview_id);
    click(&mut a, &button);
    click(&mut a, "open");
    assert!(a.preview.is_none() && lit_eyes(&a).is_empty());
    let open = a
        .outbox
        .iter()
        .find(|m| m["method"] == "winc/openFile")
        .unwrap();
    assert_eq!(
        open["params"]["column"],
        a.graph.nodes[shared].sites[0].column
    );
}
#[test]
fn preview_late_reads_cannot_reopen_retarget_or_light_a_navigation() {
    let mut a = closed_target("utf-16", 5);
    eye(&mut a, 1);
    let old = query(&a, "winc/readFile");
    eye(&mut a, 0);
    a.receive(&json!({"id":old,"result":{"text":"old\nold"}}));
    assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "tick");
    assert!(a.previewing(Some(0)));
    eye(&mut a, 1);
    let request = query(&a, "winc/readFile");
    a.receive(&json!({"id":request,"error":{"code":-32001}}));
    assert!(a.preview.as_ref().unwrap().info.contains("unavailable"));
    assert!(a.previewing(Some(1)));
    eye(&mut a, 1);
    assert!(a.preview.is_none());
    eye(&mut a, 1);
    let request = query(&a, "winc/readFile");
    click(&mut a, "close");
    a.receive(&json!({"id":request,"result":{"text":"new\nnew"}}));
    assert!(a.preview.is_none() && lit_eyes(&a).is_empty());
    let go = format!("go-{}-0", a.epoch);
    click(&mut a, &go);
    assert_eq!(a.selected, Some(0));
    assert!(lit_eyes(&a).is_empty());
}
#[test]
fn manual_preview_survives_condition_reordering_until_filtered_or_folded() {
    use std::time::{Duration, Instant};
    let mut a = App::default();
    a.opened = true;
    a.width = 624;
    a.height = 960;
    a.docs.insert(1,Doc::new("D:/work/main.c","c",
        "void Run(){\n#if 0\n Disabled();\n#endif\n First();\n}\nvoid Disabled(){}\nvoid First(){ Shared(); }\nvoid Shared(){}".into(),1));
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "lock");
    let first = a.graph.roots[1][1];
    let fold = format!("fold-{}-{first}", a.epoch);
    click(&mut a, &fold);
    let old = a.graph.nodes[first].children[0];
    eye(&mut a, old);
    let wait = |a: &mut App| {
        let end = Instant::now() + Duration::from_secs(4);
        while a.profiles.due.is_some() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
            a.tick();
        }
    };
    for _ in 0..2 {
        click(&mut a, "profile-link");
        assert!(a.profiles.due.is_some() && a.previewing(Some(old)));
        wait(&mut a);
        let branch = a.preview_branch().unwrap();
        assert_ne!(old, branch);
        assert_eq!(a.graph.nodes[branch].hit.place.name, "Shared");
        assert_eq!(a.graph.roots[1].len(), 1);
        assert_eq!(lit_eyes(&a).len(), 1);
        click(&mut a, "profile-link");
        assert_eq!(a.graph.roots[1].len(), 2);
        assert!(a.previewing(Some(old)) && a.profiles.due.is_none());
    }
    click(&mut a, "collapse-all");
    assert!(a.preview.is_none() && lit_eyes(&a).is_empty());
    let disabled = a.graph.roots[1][0];
    eye(&mut a, disabled);
    click(&mut a, "profile-link");
    wait(&mut a);
    assert!(a.preview.is_none() && lit_eyes(&a).is_empty());
    assert!(a.locked && a.graph.center.as_ref().unwrap().name == "Run");
}
#[test]
fn auto_preview_lights_the_definition_and_manual_override_survives_switch_off() {
    let mut a = preview_fixture();
    let first = a.graph.roots[1][0];
    let second = a.graph.roots[1][1];
    click(&mut a, "maximize-graph");
    click(&mut a, "auto-preview");
    assert!(a.previewing(None));
    a.active = Some((1, 1, 14));
    a.refresh();
    assert!(a.previewing(Some(first)));
    a.active = Some((1, 1, 22));
    a.refresh();
    assert!(a.previewing(Some(second)));
    eye(&mut a, first);
    click(&mut a, "auto-preview");
    assert!(!a.reader.auto && a.previewing(Some(first)));
    click(&mut a, "auto-preview");
    assert!(a.previewing(Some(second)));
    click(&mut a, "auto-preview");
    assert!(lit_eyes(&a).is_empty() && a.preview.is_none());
    assert!(a.locked && a.graph.center.as_ref().unwrap().name == "Run");
}

#[test]
fn bookmarks_reanchor_search_and_transfer_json() {
    let mut a = App::default();
    a.opened = true;
    a.index.set_root(Some(r"D:\work".into()));
    a.index.authorized = true;
    let text = "void Run(void){\n    int value = 1;\n    value++;\n}\nvoid Idle(void){}\n";
    let mut d = Doc::new(r"D:\work\main.c", "c", text.into(), 1);
    d.parse();
    a.docs.insert(1, d);
    a.active = Some((1, 1, 1));
    a.project.bookmarks.push(crate::app::Bookmark {
        place: Place {
            path: r"D:\work\main.c".into(),
            name: "value".into(),
            line: 3,
            column: 7,
        },
        note: "loop counter".into(),
        anchor: "value++;".into(),
        moved: false,
    });
    a.refresh();
    assert_eq!(a.project.bookmarks[0].place.line, 3);
    assert!(!a.project.bookmarks[0].moved);
    let shifted = "void Run(void){\n    int value = 1;\n\n\n    value++;\n}\nvoid Idle(void){}\n";
    let mut d = Doc::new(r"D:\work\main.c", "c", shifted.into(), 2);
    d.parse();
    a.docs.insert(1, d);
    a.refresh();
    assert_eq!(a.project.bookmarks[0].place.line, 5);
    assert_eq!(a.project.bookmarks[0].place.column, 5);
    assert!(a.project.bookmarks[0].moved);
    assert_eq!(a.project.bookmarks[0].anchor, "value++;");
    a.task = crate::app::Task::Bookmarks;
    a.receive(&event(
        "winc/input",
        json!({"page":"explore","id":"bookmark-search","value":"missing"}),
    ));
    let rendered = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(!rendered.contains("bookmark-open-0"));
    assert!(rendered.contains("No bookmarks match"));
    a.receive(&event(
        "winc/input",
        json!({"page":"explore","id":"bookmark-search","value":"loop main"}),
    ));
    let rendered = serde_json::to_string(&crate::ui::render(&a)).unwrap();
    assert!(rendered.contains("bookmark-open-0"));
    assert!(rendered.contains("main.c"));
    click(&mut a, "bookmark-export");
    let write = a
        .outbox
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/writeFile")
        .cloned()
        .unwrap();
    assert!(
        write["params"]["path"]
            .as_str()
            .unwrap()
            .ends_with(".codescope-bookmarks.json")
    );
    let exported = write["params"]["text"].as_str().unwrap().to_owned();
    assert!(exported.contains("loop counter") && exported.contains("value++;"));
    a.receive(&json!({"id": write["id"], "result": {}}));
    a.project.bookmarks.clear();
    click(&mut a, "bookmark-import");
    let choose = a
        .outbox
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/chooseFile")
        .cloned()
        .unwrap();
    a.receive(&json!({
        "id": choose["id"],
        "result": {"paths": [r"D:\work\saved-bookmarks.json"]}
    }));
    let read = a
        .outbox
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/readFile")
        .cloned()
        .unwrap();
    a.receive(&json!({"id": read["id"], "result": {"text": exported}}));
    assert_eq!(a.project.bookmarks.len(), 1);
    assert_eq!(a.project.bookmarks[0].note, "loop counter");
    assert_eq!(a.project.bookmarks[0].anchor, "value++;");
}

#[test]
fn graph_filters_generated_files_paths_and_depth_and_exports() {
    let mut a = App::default();
    a.opened = true;
    a.width = 624;
    a.height = 950;
    a.docs.insert(
        1,
        Doc::new(
            "D:/work/main.c",
            "c",
            "void Run(){ App(); Deep(); Rte_Generated(); }\n".into(),
            1,
        ),
    );
    a.docs.insert(
        2,
        Doc::new(
            "D:/work/app.c",
            "c",
            "void App(){ Helper(); }\nvoid Helper(){}\n".into(),
            1,
        ),
    );
    a.docs.insert(
        3,
        Doc::new(
            "D:/work/deep.c",
            "c",
            "void Deep(){ Deeper(); }\nvoid Deeper(){}\n".into(),
            1,
        ),
    );
    a.docs.insert(
        4,
        Doc::new(
            "D:/work/Rte_main.c",
            "c",
            "void Rte_Generated(){ Gen(); }\nvoid Gen(){}\n".into(),
            1,
        ),
    );
    a.active = Some((1, 1, 6));
    a.refresh();
    let names = |a: &App| -> Vec<String> {
        a.graph.roots[Direction::Out.slot()]
            .iter()
            .map(|&i| a.graph.nodes[i].hit.place.name.clone())
            .collect()
    };
    assert_eq!(names(&a), ["App", "Deep", "Rte_Generated"]);
    a.options.hide_generated = true;
    a.rebuild_graph();
    assert_eq!(names(&a), ["App", "Deep"]);
    a.options.file_filter = "app.c".into();
    a.rebuild_graph();
    assert_eq!(names(&a), ["App"]);
    a.options.file_filter.clear();
    a.options.hide_generated = false;
    a.options.max_depth = 1;
    a.rebuild_graph();
    click(&mut a, "expand-all");
    assert!(
        !serde_json::to_string(&crate::ui::render(&a))
            .unwrap()
            .contains("Deeper")
    );
    a.options.max_depth = 0;
    a.rebuild_graph();
    click(&mut a, "expand-all");
    assert!(
        serde_json::to_string(&crate::ui::render(&a))
            .unwrap()
            .contains("Deeper")
    );

    a.index.set_root(Some(r"D:\work".into()));
    a.index.authorized = true;
    a.options.visible = true;
    for (id, suffix, marker) in [
        ("graph-export-mermaid", ".mmd", "flowchart LR"),
        ("graph-export-dot", ".dot", "digraph CallGraph"),
        ("graph-export-json", ".json", "\"center\""),
    ] {
        click(&mut a, id);
        let write = a
            .outbox
            .iter()
            .rev()
            .find(|m| m["method"] == "winc/writeFile")
            .cloned()
            .unwrap();
        assert!(write["params"]["path"].as_str().unwrap().ends_with(suffix));
        assert!(
            write["params"]["text"].as_str().unwrap().contains(marker),
            "{id}"
        );
        a.receive(&json!({"id": write["id"], "result": {}}));
    }
}

#[test]
fn cache_diagnostics_distinguish_corrupt_and_wrong_workspace() {
    let base = std::env::temp_dir().join(format!(
        "codescope-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = base.join("project");
    let cache = base.join("project.codescope");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let mut index = crate::index::Index::default();
    index.set_root(Some(root.clone()));
    index.lang = crate::locale::Lang::Zh;
    index.authorized = true;
    std::fs::write(cache.join("index.json"), b"{").unwrap();
    index.restore();
    assert!(index.failed);
    assert_eq!(index.issue, Some(crate::index::CacheFailure::Corrupt));
    assert!(index.issue_detail().is_some());
    assert!(index.status().contains("索引无法读取"));
    index.failed = false;
    index.issue = None;
    std::fs::write(
        cache.join("index.json"),
        br#"{"format":4,"root":"another","scope":[],"skipped":0,"files":[]}"#,
    )
    .unwrap();
    index.restore();
    assert_eq!(
        index.issue,
        Some(crate::index::CacheFailure::WrongWorkspace)
    );
    assert!(index.issue_detail().unwrap().contains("工作区"));
    std::fs::remove_dir_all(base).unwrap();
}

mod workspace_ui {
    use super::*;
    use crate::app::{Panel, Task};

    fn screen(a: &App) -> String {
        serde_json::to_string(&crate::ui::render(a)).unwrap()
    }

    fn press(a: &mut App, id: &str) {
        let view = screen(a);
        assert!(
            view.contains(&format!("\"id\":\"{id}\"")),
            "unreachable {id}"
        );
        click(a, id);
    }

    fn step(a: &mut App, i: usize) {
        press(a, &format!("step-{}-{i}", a.epoch));
    }

    fn bookmarks_fixture() -> App {
        let mut a = App::default();
        a.opened = true;
        a.task = Task::Bookmarks;
        a.index.set_root(Some(r"D:\work".into()));
        a.index.authorized = true;
        a.width = 624;
        for (path, line, column, note, anchor) in [
            (r"D:\work\src\AppCtrl.c", 181, 2, "", "}"),
            (
                "d:/work/src/APPCTRL.C",
                173,
                79,
                "检查上报条件",
                "Report();",
            ),
            (r"D:\work\src\AppCtrl.c", 163, 3, "", "{"),
            (r"D:\work\src\AppCtrl.c", 173, 1, "", "Report();"),
            (r"D:\work\test\AppCtrl.c", 173, 79, "mock", "Fake();"),
        ] {
            a.project.bookmarks.push(crate::app::Bookmark {
                place: Place {
                    path: path.into(),
                    name: "Dem_Serve".into(),
                    line,
                    column,
                },
                note: note.into(),
                anchor: anchor.into(),
                moved: false,
            });
        }
        a
    }

    #[test]
    fn bookmark_groups_keep_real_indices_and_jump_to_saved_column() {
        let mut a = bookmarks_fixture();
        let contents = screen(&a);
        assert_eq!(contents.matches("\"id\":\"bookmark-group-").count(), 2);
        let order = [2, 3, 1, 0, 4].map(|i| contents.find(&format!("bookmark-open-{i}")).unwrap());
        assert!(order.windows(2).all(|w| w[0] < w[1]));
        assert!(contents.contains("Start of block") && contents.contains("End of block"));
        press(&mut a, "bookmark-open-1");
        assert_eq!(a.bookmark_draft, "检查上报条件");
        let jump = a
            .outbox
            .iter()
            .find(|m| m["method"] == "winc/openFile")
            .unwrap();
        assert_eq!(jump["params"]["path"], "d:/work/src/APPCTRL.C");
        assert_eq!(jump["params"]["column"], 79);
        assert_eq!(jump["params"]["line"], 173);
        assert!(screen(&a).contains("Current"));
        press(&mut a, "bookmark-edit-1");
        a.receive(&event(
            "winc/input",
            json!({"id":"bookmark-edit-text","page":"explore","value":"新备注"}),
        ));
        press(&mut a, "bookmark-edit-4");
        assert_eq!(a.bookmark_edit, Some(1));
        press(&mut a, "bookmark-delete-0");
        assert_eq!(a.bookmark_edit, Some(0));
        press(&mut a, "bookmark-edit-save");
        assert_eq!(a.project.bookmarks[0].note, "新备注");
        assert_eq!(a.bookmark_draft, "新备注");
        assert_eq!(a.project.bookmarks[3].note, "mock");
        assert!(
            a.outbox
                .iter()
                .any(|m| m["method"] == "winc/setInput" && m["params"]["value"] == "新备注")
        );
    }

    #[test]
    fn bookmark_filters_reveal_matches_and_restore_folds_on_escape() {
        let mut a = bookmarks_fixture();
        press(&mut a, "bookmark-group-0");
        let collapsed = screen(&a);
        assert!(!collapsed.contains("bookmark-open-1") && collapsed.contains("bookmark-open-4"));
        press(&mut a, "bookmark-noted");
        let filtered = screen(&a);
        assert!(filtered.contains("2 / 5") && filtered.contains("bookmark-open-1"));
        assert!(!filtered.contains("bookmark-open-0"));
        a.receive(&event(
            "winc/input",
            json!({"id":"bookmark-search","page":"explore","value":"AppCtrl L173:79 检查"}),
        ));
        let matches = screen(&a);
        assert!(matches.contains("1 / 5") && !matches.contains("bookmark-open-4"));
        a.receive(&event(
            "winc/key",
            json!({"page":"explore","id":"bookmark-search","key":"escape"}),
        ));
        assert_eq!(screen(&a), collapsed);
        assert!(a.outbox.iter().any(|m| m["method"] == "winc/setInput"
            && m["params"]["id"] == "bookmark-search"
            && m["params"]["value"] == ""));
        press(&mut a, "bookmark-fold-0");
        assert!(screen(&a).contains("bookmark-open-1"));
        a.receive(&event(
            "winc/input",
            json!({"id":"bookmark-search","page":"explore","value":"unmatched"}),
        ));
        press(&mut a, "bookmark-show-all");
        assert_eq!(a.bookmark_query, "");
        assert!(screen(&a).contains("bookmark-open-2"));
    }

    #[test]
    fn bookmark_cancel_and_clear_are_scoped_to_the_visible_workspace() {
        let mut a = bookmarks_fixture();
        press(&mut a, "bookmark-edit-1");
        a.receive(&event(
            "winc/input",
            json!({"page":"explore","id":"bookmark-edit-text","value":"discard"}),
        ));
        a.receive(&event(
            "winc/key",
            json!({"page":"explore","id":"bookmark-edit-text","key":"escape"}),
        ));
        assert!(a.bookmark_edit.is_none());
        assert_eq!(a.project.bookmarks[1].note, "检查上报条件");
        press(&mut a, "clear-bookmarks");
        press(&mut a, "bookmark-clear-cancel");
        click(&mut a, "bookmark-clear-confirm");
        assert_eq!(a.project.bookmarks.len(), 5);
        press(&mut a, "clear-bookmarks");
        press(&mut a, "tab-project");
        click(&mut a, "bookmark-clear-confirm");
        assert_eq!(a.project.bookmarks.len(), 5);
        a.task = Task::Bookmarks;
        press(&mut a, "bookmark-fold-0");
        press(&mut a, "bookmark-noted");
        press(&mut a, "clear-bookmarks");
        assert!(screen(&a).contains("Delete all 5"));
        press(&mut a, "bookmark-clear-confirm");
        assert!(a.project.bookmarks.is_empty());
        assert!(!a.project.noted_only && a.project.collapsed_files.is_empty());
        assert!(screen(&a).contains("No bookmarks yet"));
        let mut a = bookmarks_fixture();
        press(&mut a, "bookmark-fold-0");
        press(&mut a, "bookmark-noted");
        press(&mut a, "clear-bookmarks");
        a.receive(&event("winc/workspaceChanged", json!({"path":r"D:\next"})));
        assert!(a.project.collapsed_files.is_empty());
        assert!(!a.project.noted_only && !a.project.confirm_clear);
    }

    #[test]
    fn bookmark_save_does_not_copy_a_draft_across_files() {
        let mut a = bookmarks_fixture();
        press(&mut a, "bookmark-open-1");
        a.receive(&event(
            "winc/input",
            json!({"id":"bookmark-note","page":"explore","value":"in progress"}),
        ));
        press(&mut a, "bookmark-open-4");
        assert_eq!(a.bookmark_draft, "in progress");
        assert!(screen(&a).contains("Draft"));
        press(&mut a, "bookmark-save");
        let id = query(&a, "winc/getEditor");
        a.receive(
            &json!({"id":id,"result":{"path":r"D:\work\test\AppCtrl.c","document":78,"revision":1,
            "text":"void Dem_Serve(void){}","selections":[{"end":{"line":1,"column":6}}]}}),
        );
        assert_eq!(a.project.bookmarks.len(), 5);
        assert_eq!(a.project.bookmarks[1].note, "检查上报条件");
        assert_eq!(a.project.bookmarks[4].note, "mock");
        assert_eq!(a.bookmark_draft, "in progress");
        assert!(a.outbox.iter().any(|m| {
            m["method"] == "winc/notify"
                && m["params"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("Cursor moved")
        }));
    }

    #[test]
    fn bookmark_capacity_with_long_names_and_notes_fits_host_page_limits() {
        fn visit(node: &Value, depth: usize) -> usize {
            assert!(depth <= 8, "too deeply nested: {depth}");
            1 + node["children"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| visit(c, depth + 1))
                .sum::<usize>()
        }
        let mut a = bookmarks_fixture();
        let mut b = a.project.bookmarks[1].clone();
        b.note = "备".repeat(2048);
        b.place.name = "VeryLongName".repeat(64);
        a.project.bookmarks = (0..200)
            .map(|i| {
                b.place.path = format!(
                    r"D:\work\{}\include\{i:03}\{}.c",
                    "group".repeat(8),
                    "name".repeat(15)
                );
                b.clone()
            })
            .collect();
        for width in [256, 624] {
            a.width = width;
            let panel = crate::ui::render(&a);
            assert!(panel.iter().map(|n| visit(n, 0)).sum::<usize>() <= 4096);
            assert_eq!(screen(&a).matches("\"id\":\"bookmark-open-").count(), 200);
        }
    }

    #[test]
    fn four_tabs_route_tools_and_restore_selection_in_both_locales() {
        for locale in ["zh-CN", "en-US"] {
            for width in [256, 336, 448, 624] {
                let mut a = preview_fixture();
                a.lang = crate::locale::Lang::from_tag(locale);
                a.width = width;
                a.index.root = Some("D:/work".into());
                a.index.authorized = true;
                let branch = a.graph.roots[1][0];
                eye(&mut a, branch);
                let diagram = current_diagram(&a);
                for (tab, task, controls) in [
                    (
                        "tab-analysis",
                        Task::Analysis,
                        vec![
                            "references",
                            "callbacks",
                            "call-sites",
                            "call-path",
                            "entry-points",
                            "preview-references",
                        ],
                    ),
                    (
                        "tags",
                        Task::Bookmarks,
                        vec![
                            "bookmark-refresh",
                            "bookmark-note",
                            "bookmark-save",
                            "bookmark-import",
                            "bookmark-export",
                            "bookmark-search",
                        ],
                    ),
                    (
                        "tab-project",
                        Task::Project,
                        vec![
                            "symbols", "outline", "scope", "reindex", "branches", "defines",
                            "history", "marks", "semantic", "help", "follow",
                        ],
                    ),
                    (
                        "tab-calls",
                        Task::Calls,
                        vec![
                            "trace",
                            "graph-options",
                            "maximize-graph",
                            "maximize-details",
                            "layout",
                            "auto-preview",
                            "lock",
                            "preview-symbol",
                        ],
                    ),
                ] {
                    press(&mut a, tab);
                    assert_eq!(a.task, task);
                    let view = screen(&a);
                    for id in controls {
                        assert!(
                            view.contains(&format!("\"id\":\"{id}\"")),
                            "{tab} missing {id}"
                        );
                    }
                    assert_eq!(
                        view.matches("\"primary\":true").count(),
                        if task == Task::Bookmarks { 2 } else { 1 }
                    );
                    assert_eq!(
                        view.contains("\"id\":\"relationships\""),
                        task == Task::Calls
                    );
                    assert!(a.locked && a.previewing(Some(branch)));
                }
                assert_eq!(current_diagram(&a), diagram);
                press(&mut a, "tab-project");
                press(&mut a, "symbols");
                assert!(a.reader.visible());
                press(&mut a, "tab-analysis");
                assert!(!a.reader.visible());
                press(&mut a, "call-sites");
                assert!(screen(&a).contains("report-tree"));
                press(&mut a, "report-close");
                assert_eq!(a.task, Task::Analysis);
                press(&mut a, "tab-calls");
                assert!(a.graph.nodes[branch].expanded);
            }
        }
    }

    #[test]
    fn trace_walks_unexpanded_branches_and_returns_without_moving_editor_or_tree() {
        let mut a = preview_fixture();
        click(&mut a, "graph-apply"); // new, completely unloaded graph
        let first = a.graph.roots[1][0];
        assert!(!a.graph.nodes[first].loaded);
        let cursor = a.active;
        let history = a.trail.past.clone();
        let epoch = a.epoch;
        press(&mut a, "trace");
        assert!(a.previewing(None));
        step(&mut a, first);
        let shared = a.graph.nodes[first].children[0];
        assert!(a.previewing(Some(first)));
        assert!(!a.graph.nodes[first].expanded);
        step(&mut a, shared);
        assert_eq!(a.trace_path(), [first, shared]);
        assert!(a.previewing(Some(shared)));
        let recursive = a.graph.nodes[shared].children[0];
        assert!(a.graph.nodes[recursive].looped);
        assert!(!screen(&a).contains(&format!("step-{epoch}-{recursive}")));
        click(&mut a, &format!("step-{epoch}-{recursive}"));
        assert_eq!(a.trace_path(), [first, shared]);
        for expected in [Some(0), Some(1), None] {
            let toggle = format!("preview-site-{}", a.preview_id);
            press(&mut a, &toggle);
            assert_eq!(a.preview_sites(), Some((shared, expected)));
        }
        press(&mut a, "tab-project");
        press(&mut a, "tab-calls");
        assert_eq!(a.trace_path(), [first, shared]);
        press(&mut a, &format!("return-{epoch}-1"));
        assert!(a.previewing(Some(first)));
        press(&mut a, &format!("hop-{epoch}-0"));
        assert!(a.trace_path().is_empty() && a.previewing(None));
        press(&mut a, "trace");
        assert!(!a.trace.active && a.locked);
        assert_eq!(a.active, cursor);
        assert_eq!(a.trail.past, history);
        assert_eq!(a.epoch, epoch);
        assert!(a.graph.nodes.iter().all(|b| !b.expanded));
        assert!(a.outbox.iter().all(|msg| msg["method"] != "winc/openFile"));
    }

    #[test]
    fn trace_rebinds_after_filter_refresh_and_drops_removed_edges_and_stale_clicks() {
        use std::time::{Duration, Instant};
        let mut a = App::default();
        a.opened = true;
        a.docs.insert(1,Doc::new("D:/work/main.c","c",
            "void Root(){\n#if 0\n Disabled();\n#endif\n Mid();\n}\nvoid Disabled(){}\nvoid Mid(){ Leaf(); }\nvoid Leaf(){}".into(),1));
        a.active = Some((1, 1, 6));
        a.refresh();
        press(&mut a, "lock");
        press(&mut a, "trace");
        let old = a.epoch;
        let mid = a.graph.roots[1][1];
        step(&mut a, mid);
        let leaf = a.graph.nodes[mid].children[0];
        step(&mut a, leaf);
        assert!(a.previewing(Some(leaf)));
        press(&mut a, "branches");
        press(&mut a, "profile-link");
        let end = Instant::now() + Duration::from_secs(4);
        while a.profiles.due.is_some() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
            a.tick();
        }
        assert!(a.epoch > old);
        assert_eq!(a.trace_path().len(), 2);
        assert_eq!(a.preview.as_ref().unwrap().hit.place.name, "Leaf");
        assert!(a.previewing(a.trace_path().last().copied()));
        click(&mut a, &format!("hop-{old}-0"));
        assert_eq!(a.trace_path().len(), 2);
        press(&mut a, "graph-options");
        press(&mut a, "graph-depth");
        assert_eq!(a.trace_path().len(), 1);
        // The #if inspector still displays the original source, including Leaf.
        // Only the call path, next hops and preview obey the depth limit.
        let nodes = crate::ui::render(&a);
        for id in ["trace-path", "trace-next"] {
            let area = nodes.iter().find(|v| v["id"] == id).unwrap();
            assert!(!area.to_string().contains("Leaf"));
        }
        assert!(a.preview.is_none());
        a.options.exclude = "Mid".into();
        press(&mut a, "graph-apply");
        assert!(a.trace_path().is_empty() && a.locked && a.preview.is_none());
        press(&mut a, "graph-file");
        assert!(!screen(&a).contains("center-file"));
        press(&mut a, "trace");
        assert!(!screen(&a).contains("center-file"));
    }

    #[test]
    fn trace_handles_upstream_direction_changes_and_exclusive_layouts() {
        let mut a = preview_fixture();
        press(&mut a, "incoming");
        press(&mut a, "layout");
        press(&mut a, "trace");
        let caller = a.graph.roots[0][0];
        step(&mut a, caller);
        assert_eq!(a.trace_path(), [caller]);
        assert!(a.previewing(Some(caller)));
        press(&mut a, "maximize-details");
        assert_eq!(a.panel, Panel::Details);
        assert!(screen(&a).contains("preview-symbol"));
        press(&mut a, "maximize-details");
        press(&mut a, "maximize-graph");
        assert!(screen(&a).contains("trace-path") && a.previewing(Some(caller)));
        press(&mut a, "outgoing");
        assert!(a.trace_path().is_empty() && !a.previewing(Some(caller)));
        press(&mut a, "trace");
        assert!(screen(&a).contains("\"id\":\"calls\""));
        press(&mut a, "layout");
        assert!(screen(&a).contains("relationships"));
    }

    #[test]
    fn tab_change_discards_late_reports_and_keeps_host_specific_controls() {
        let mut a = preview_fixture();
        press(&mut a, "tab-analysis");
        press(&mut a, "call-path");
        let request = query(&a, "winc/showInput");
        press(&mut a, "tab-project");
        a.receive(&json!({"id":request,"result":{"value":"Shared"}}));
        assert_eq!(a.task, Task::Project);
        assert!(a.research.title.is_empty());
        assert!(!screen(&a).contains("\"id\":\"tint\""));
        a.editor_colors = true;
        a.subscribed = false;
        let view = screen(&a);
        assert!(view.contains("\"id\":\"tint\""));
        assert!(!view.contains("\"id\":\"marks\"") && !view.contains("\"id\":\"semantic\""));
        press(&mut a, "tab-calls");
        press(&mut a, "graph-options");
        let graph = screen(&a);
        for key in [
            "graph-levels",
            "graph-depth",
            "graph-generated",
            "graph-resolved",
            "graph-macros",
            "graph-file",
            "graph-clear",
            "graph-unique",
            "graph-export-json",
            "graph-export-dot",
            "graph-export-mermaid",
            "collapse-all",
            "expand-all",
        ] {
            assert!(graph.contains(&format!("\"id\":\"{key}\"")));
        }
    }

    #[test]
    fn mixed_wrapper_and_direct_calls_keep_separate_sources_and_targets() {
        let mut a = App::default();
        a.opened = true;
        a.docs.insert(
            1,
            Doc::new(
                "D:/work/wrapper.c",
                "c",
                "#define WRAP() End()\nvoid End(){}\nvoid Run(){ WRAP(); End(); }".into(),
                1,
            ),
        );
        a.active = Some((1, 3, 6));
        a.refresh();
        press(&mut a, "tab-analysis");
        press(&mut a, "call-sites");
        assert!(!a.research.result.partial);
        let rows: Vec<_> = a
            .research
            .result
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.call_target.as_ref().is_some_and(|t| t.name == "End"))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].1.place.name, "WRAP");
        assert!(rows[0].1.evidence.contains("WRAP") && rows[0].1.evidence.contains("End"));
        assert_eq!(rows[1].1.place.name, "End");
        assert!(rows[1].1.evidence.is_empty());
        let target = format!("reference-target-{}-{}", a.research.stamp, rows[0].0);
        assert!(screen(&a).contains(&target));
        press(&mut a, "tab-calls");
        click(&mut a, &target);
        assert!(a.outbox.iter().all(|msg| msg["method"] != "winc/openFile"));
    }

    #[test]
    fn index_actions_follow_permissions_and_folder_entry_is_unique() {
        let mut a = preview_fixture();
        a.index.root = Some("D:/work".into());
        a.index.complete = true;
        for tab in ["tab-project", "tab-calls"] {
            press(&mut a, tab);
            a.index.authorized = false;
            a.index.waiting = true;
            let view = screen(&a);
            for key in ["retry", "scope", "reindex", "index-rebuild"] {
                assert!(!view.contains(&format!("\"id\":\"{key}\"")));
            }
            a.index.waiting = false;
            a.index.denied = true;
            assert!(screen(&a).contains("\"id\":\"retry\""));
            a.index.denied = false;
            a.index.authorized = true;
            a.index.failed = true;
            let view = screen(&a);
            assert_eq!(view.matches("\"id\":\"scope\"").count(), 1);
            assert!(view.contains("\"id\":\"index-rebuild\""));
        }
    }
}

#[test]
fn wide_graph_visits_all_callers_and_callees_after_filter_and_layout_changes() {
    let mut a = App::default();
    a.opened = true;
    a.width = 594;
    let mut source = String::from("void Center(void){");
    for i in 0..123 {
        source.push_str(&format!("Sink{i}();"));
    }
    source.push_str("}\n");
    for i in 0..521 {
        source.push_str(&format!("void Client{i:03}(void){{Center(); Center();}}\n"));
    }
    a.docs
        .insert(1, Doc::new("D:/work/large.c", "c", source, 1));
    a.active = Some((1, 1, 6));
    a.refresh();
    assert_eq!(a.graph.roots.each_ref().map(Vec::len), [521, 123]);
    assert!(!a.graph.clipped);
    for width in [256, 594] {
        a.width = width;
        for (dir, prefix) in [(Direction::In, "left-"), (Direction::Out, "right-")] {
            a.focus = Some(dir);
            a.offsets = [0; 2];
            let mut seen = Vec::new();
            loop {
                let g = current_diagram(&a);
                seen.extend(visible_cards(&g));
                assert!(seen.len() <= a.graph.roots[dir.slot()].len());
                let Some(next) = g["hotspots"].as_array().unwrap().iter().find(|v| {
                    v["id"].as_str().unwrap().starts_with(prefix) && v["tooltip"] == "Next group"
                }) else {
                    break;
                };
                click(&mut a, next["id"].as_str().unwrap());
                a.outbox.clear();
            }
            assert_eq!(seen, a.graph.roots[dir.slot()]);
        }
    }
    let stale = format!("go-{}-520", a.epoch);
    a.focus = None;
    a.options.exclude = "Client0*, Client1*, Client2*, Client3*, Client4*, Sink0".into();
    a.rebuild_graph();
    assert_eq!(a.graph.roots.each_ref().map(Vec::len), [21, 122]);
    assert_eq!(a.graph.nodes[0].hit.place.name, "Client500");
    assert_eq!(a.graph.nodes[20].sites.len(), 2);
    assert_eq!(a.graph.nodes.last().unwrap().hit.place.name, "Sink122");
    a.outbox.clear();
    click(&mut a, &stale);
    assert!(a.outbox.is_empty());
}

#[test]
fn bulk_expansion_keeps_complete_groups_and_coalesces_intermediate_frames() {
    let mut a = App::default();
    a.opened = true;
    a.width = 590;
    let mut body = String::from("void Target(void){}\n");
    for i in 0..300 {
        body.push_str(&format!(
            "void Child{i}(){{Target();}}\nvoid Parent{i}(){{Child{i}();}}\n"
        ));
    }
    a.docs.insert(1, Doc::new("D:/work/calls.c", "c", body, 1));
    a.active = Some((1, 1, 6));
    a.refresh();
    a.outbox.clear();
    click(&mut a, "expand-all");
    assert!(a.graph.expanding.is_some());
    for _ in 0..700 {
        let Some((i, _)) = a.graph.expanding else {
            break;
        };
        a.graph.expanding = Some((i, std::time::Instant::now()));
        a.tick();
    }
    assert!(a.graph.expanding.is_none());
    assert_eq!(
        a.outbox
            .iter()
            .filter(|m| m["method"] == "winc/render")
            .count(),
        2
    );
    assert_eq!(a.graph.nodes.len(), 600);
    assert_eq!(
        crate::diagram::visible_nodes(&a.graph, Direction::In).len(),
        600
    );
    assert!(!a.graph.clipped);
    click(&mut a, "collapse-all");
    assert_eq!(
        crate::diagram::visible_nodes(&a.graph, Direction::In).len(),
        300
    );
}

#[test]
fn changing_an_unsaved_wrapper_invalidates_its_reverse_edges() {
    let mut a = App::default();
    a.opened = true;
    a.active = Some((1, 1, 6));
    a.docs.insert(
        1,
        Doc::new(
            "D:/work/target.c",
            "c",
            "void Target(void){}\nvoid Other(void){}".into(),
            1,
        ),
    );
    a.docs.insert(
        2,
        Doc::new(
            "D:/work/client.c",
            "c",
            "#define DO(x) Target()\nvoid Test(void){ DO(1); DO(2); }".into(),
            1,
        ),
    );
    a.refresh();
    assert_eq!(a.graph.roots[0].len(), 1);
    assert_eq!(a.graph.nodes[0].sites.len(), 2);
    assert_eq!(a.graph.nodes[0].via.as_ref().unwrap().label(), "DO");
    a.receive(&event("winc/documentChanged",json!({
        "document":2,"revision":2,"text":"#define DO(x) Other()\nvoid Test(void){ DO(1); DO(2); }"
    })));
    a.refresh();
    assert!(a.graph.roots[0].is_empty());
    a.active = Some((1, 2, 6));
    a.refresh();
    assert_eq!(a.graph.roots[0].len(), 1);
    assert_eq!(a.graph.nodes[0].sites.len(), 2);
}

#[test]
fn automatic_budget_still_allows_manual_expansion_of_a_late_branch() {
    let mut a = App::default();
    a.opened = true;
    a.docs.insert(
        1,
        Doc::new(
            "D:/work/budget.c",
            "c",
            "void Center() {Child();}\nvoid Child(){End();}\nvoid End(){}".into(),
            1,
        ),
    );
    a.active = Some((1, 1, 6));
    a.refresh();
    a.graph.populate(
        None,
        Direction::In,
        (0..MAX_BRANCHES)
            .map(|n| Hit::local(location("Caller", n + 1)))
            .collect(),
        "test",
    );
    click(&mut a, "expand-all");
    for _ in 0..32 {
        let Some((i, _)) = a.graph.expanding else {
            break;
        };
        a.graph.expanding = Some((i, std::time::Instant::now()));
        a.tick();
    }
    assert!(a.graph.clipped);
    let key = format!("fold-{}-0", a.epoch);
    click(&mut a, &key);
    assert_eq!(a.graph.nodes[0].children.len(), 1);
    assert_eq!(a.graph.nodes.last().unwrap().hit.place.name, "End");
    click(&mut a, "collapse-all");
    assert!(!a.graph.clipped);
    assert_eq!(a.graph.roots[0].len(), MAX_BRANCHES);
}

mod p0;
