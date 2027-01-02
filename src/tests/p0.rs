use super::*;
use crate::app::{GroupBy, GroupRow, RefFilter};
use crate::index::references::Access;
use std::time::{Duration, Instant};

fn select(a: &mut App, word: &str, n: usize) {
    let id = preview_links(a)
        .into_iter()
        .filter(|(w, _)| w == word)
        .nth(n)
        .unwrap()
        .1;
    click(a, &id);
}
fn selected(a: &App) -> &SelectedSymbol {
    a.preview.as_ref().unwrap().selection.as_ref().unwrap()
}
fn sel(a: &mut App, cmd: &str) {
    let id = format!("sel-{}-{cmd}", selected(a).stamp);
    assert!(
        json!(crate::ui::render(a)).to_string().contains(&id),
        "{id}"
    );
    click(a, &id)
}
fn position(a: &mut App, cmd: &str) -> Value {
    let id = format!("pos-{}-{cmd}", a.positions.generation);
    assert!(
        json!(crate::ui::render(a)).to_string().contains(&id),
        "{id}"
    );
    a.outbox.clear();
    click(a, &id);
    a.outbox
        .iter()
        .find(|v| v["method"] == "winc/openFile")
        .unwrap()["params"]
        .clone()
}
fn finish(a: &mut App) {
    let end = Instant::now() + Duration::from_secs(6);
    while a.research.due.is_some() || a.profiles.due.is_some() || a.graph.expanding.is_some() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
        a.tick();
    }
}
#[test]
fn scope_selection_and_stale_controls() {
    let src = "void Run(int n) {\n /*🚀*/ n++; {int n=0; n+=2;} n=n+1;\n // n\n const char *s=\"n\";\n}\nvoid Other(int n){n++;}";
    let mut a = preview_app(src);
    select(&mut a, "n", 1);
    let s = selected(&a);
    assert_eq!(s.kind, "local");
    assert_eq!(s.offset, src.find("n++").unwrap());
    assert_eq!(s.matches.len(), 4);
    let rendered = json!(crate::ui::render(&a)).to_string();
    assert_eq!(rendered.matches("#08665f").count(), 1);
    assert_eq!(rendered.matches("#d6eee8").count(), 3);
    let old = s.stamp;
    select(&mut a, "n", 3);
    assert_eq!(selected(&a).matches.len(), 2);
    a.outbox.clear();
    for action in ["clear", "source", "refs", "writes", "flow"] {
        click(&mut a, &format!("sel-{old}-{action}"));
    }
    assert!(a.outbox.is_empty() && a.research.title.is_empty());
    sel(&mut a, "clear");
    assert!(
        !json!(crate::ui::render(&a))
            .to_string()
            .contains("selected-symbol")
    );
    assert!(a.previewing(None));
}
#[test]
fn matching_fields_and_type_do_not_overwrite_definition() {
    let mut a = preview_app(
        "typedef struct { int v; } A;\ntypedef struct { int v; } B;\nvoid Run(A *p, B *q){ p->v=q->v; p->v++; }",
    );
    select(&mut a, "v", 2);
    let s = selected(&a);
    assert_eq!(s.kind, "member");
    assert_eq!(s.ty.as_deref(), Some("A"));
    assert_eq!(s.matches.len(), 2);
    let dest = s.target.clone().unwrap();
    assert_eq!(dest.name, "A.v");
    sel(&mut a, "owner");
    assert_eq!(a.positions.items.last().unwrap().name, "A");
    sel(&mut a, "source");
    assert_eq!(selected(&a).target.as_ref(), Some(&dest));
    select(&mut a, "v", 3);
    assert_eq!(selected(&a).matches.len(), 1);
    assert_eq!(selected(&a).ty.as_deref(), Some("B"));
}
#[test]
fn research_uses_preview_not_active_document_and_includes_updates() {
    let mut a = preview_app("void Run(){int value=2; value=3; value++; value+=2; if(value){} }");
    a.docs.insert(
        2,
        Doc::new("D:/work/unrelated.c", "c", "int value;".into(), 1),
    );
    a.active = Some((2, 1, 5));
    a.refresh();
    select(&mut a, "value", 2);
    for cmd in ["writes", "refs", "flow"] {
        sel(&mut a, cmd);
        finish(&mut a);
        let r = &a.research;
        assert_eq!(r.title, "value");
        assert_eq!(r.flow, cmd == "flow");
        assert!(!r.result.rows.is_empty());
        assert!(r.result.rows.iter().all(|v| v.place.file() == "main.c"));
        if cmd == "writes" {
            assert!(r.filter == RefFilter::Write);
            assert_eq!(r.count(RefFilter::Both), 2);
            assert_eq!(r.visible(), 3);
            assert!(!r.shows(Access::Read));
        } else if cmd == "refs" {
            assert!(r.filter == RefFilter::All);
            assert_eq!(r.visible(), 5);
        }
        click(&mut a, "report-close");
        assert!(a.previewing(None));
    }
}
#[test]
fn exact_cross_file_history_and_branching() {
    let mut a = preview_fixture();
    eye(&mut a, "root");
    let past = a.trail.past.clone();
    let center = a.graph.center.clone();
    select(&mut a, "First", 0);
    let first = selected(&a).target.clone().unwrap();
    assert_eq!(a.positions.items.len(), 3);
    a.active = Some((2, 1, 6));
    a.refresh();
    assert!(a.previewing(None) && a.locked);
    let stale = format!("pos-{}-back", a.positions.generation);
    assert_eq!(
        position(&mut a, "back"),
        json!({"path":"D:/work/ctrl.c","view":"text","line":1,"column":13})
    );
    a.outbox.clear();
    click(&mut a, &stale);
    assert!(a.outbox.is_empty());
    assert_eq!(position(&mut a, "forward")["path"], first.path);
    sel(&mut a, "source");
    assert_eq!(selected(&a).target.as_ref(), Some(&first));
    sel(&mut a, "peek");
    assert_eq!(a.preview.as_ref().unwrap().hit.place, first);
    select(&mut a, "Shared", 1);
    assert_eq!(position(&mut a, "back")["column"], 25);
    select(&mut a, "Shared", 0);
    assert!(a.positions.forward().is_none());
    assert_eq!(position(&mut a, "back")["column"], 15);
    assert_eq!(a.trail.past, past);
    assert_eq!(a.graph.center, center);
    assert!(a.locked);
}
#[test]
fn exact_columns_after_unicode_and_live_editor_follow() {
    let mut a = preview_app("void Run(){ /*测🚀*/ Next(); }\nvoid Next(){}");
    click(&mut a, "lock");
    assert!(!a.locked);
    select(&mut a, "Next", 0);
    a.active = Some((1, 2, 6));
    a.refresh();
    assert_eq!(a.graph.center.as_ref().unwrap().name, "Next");
    assert_eq!(selected(&a).at.name, "Next");
    assert!(!a.previewing(None));
    let column = "void Run(){ /*测🚀*/ ".chars().count() + 1;
    assert_eq!(position(&mut a, "back")["column"], column);
    assert_eq!(position(&mut a, "back")["column"], 6);
    assert_eq!(position(&mut a, "forward")["column"], column);
    sel(&mut a, "center");
    assert_eq!(a.graph.center.as_ref().unwrap().name, "Next");
}
#[test]
fn positions_expire_and_invalid_snapshots_do_not_jump() {
    let mut a = preview_app("void Run(){int x; x++;}");
    let id = preview_links(&a).pop().unwrap().1;
    for _ in 0..55 {
        click(&mut a, &id);
        a.outbox.clear();
    }
    assert_eq!(a.positions.items.len(), 96);
    let old = selected(&a).stamp;
    let back = format!("pos-{}-back", a.positions.generation);
    a.docs
        .get_mut(&1)
        .unwrap()
        .change(&json!({"revision":2,"text":"void Run(){ }"}))
        .unwrap();
    click(&mut a, &format!("sel-{old}-refs"));
    click(&mut a, &back);
    assert!(a.outbox.iter().any(|v| v["method"] == "winc/notify"));
    assert!(a.outbox.iter().all(|v| v["method"] != "winc/openFile"));
    assert!(a.research.title.is_empty());
    a.receive(&event("winc/workspaceChanged", json!({})));
    assert!(a.positions.items.is_empty());
}
#[test]
fn position_history_keeps_return_available_in_header_and_deduplicates() {
    let mut a = preview_app("void Run(){ Config++; }");
    a.docs.insert(
        2,
        Doc::new("D:/work/config.h", "c", "int Config;".into(), 1),
    );
    click(&mut a, "lock");
    a.refresh();
    select(&mut a, "Config", 0);
    a.active = Some((2, 1, 5));
    a.refresh();
    assert!(a.graph.center.is_none());
    assert_eq!(position(&mut a, "back")["column"], 13);
    sel(&mut a, "source");
    assert_eq!(a.positions.items.len(), 2);
    a.receive(&event("winc/pageClosed", json!({"page":"explore"})));
    assert!(a.positions.items.is_empty());
}
fn groups_fixture() -> App {
    let mut a = App::default();
    a.opened = true;
    a.width = 624;
    a.height = 1024;
    a.index.root = Some("D:/work".into());
    for (id, path, body) in [
        (
            1,
            "main.c",
            "void Run(){Can_Rx(); Can_Tx(); CanIf_Rx(); Os_Init(); Bare();}\nvoid Caller(){Run();}",
        ),
        (
            2,
            "port/can.c",
            "void Can_Rx(){Os_Init();}\nvoid Can_Tx(){Run();}",
        ),
        (3, "board/can.c", "void CanIf_Rx(){}"),
        (4, "board/start.c", "void Os_Init(){}\nvoid Bare(){}"),
    ] {
        a.docs.insert(
            id,
            Doc::new(&format!("D:/work/{path}"), "c", body.into(), 1),
        );
    }
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "lock");
    a
}
fn buckets(a: &App) -> Vec<(String, usize, bool)> {
    a.grouped(Direction::Out)
        .groups
        .into_iter()
        .map(|g| (g.name, g.count, g.open))
        .collect()
}
fn toggle(a: &mut App, n: usize) -> String {
    let dir = Direction::Out;
    let id = a.grouped(dir).id(a, dir, n);
    click(a, &id);
    id
}
#[test]
fn relative_paths_prefix_and_stale_groups() {
    let mut a = groups_fixture();
    assert_eq!(a.options.group_by, GroupBy::None);
    click(&mut a, "graph-group-dir");
    assert_eq!(
        buckets(&a),
        [("board".into(), 3, false), ("port".into(), 2, false)]
    );
    let stale = toggle(&mut a, 1);
    click(&mut a, &stale);
    assert!(buckets(&a)[1].2 && !buckets(&a)[0].2);
    click(&mut a, "graph-group-file");
    assert_eq!(
        buckets(&a),
        [
            ("board/start.c".into(), 2, false),
            ("port/can.c".into(), 2, false),
            ("board/can.c".into(), 1, false)
        ]
    );
    click(&mut a, "graph-group-prefix");
    assert_eq!(buckets(&a)[0], ("Can".into(), 2, false));
    let old = a.grouped(Direction::Out).id(&a, Direction::Out, 1);
    a.receive(&event(
        "winc/submit",
        json!({"page":"explore","id":"graph-prefixes","value":"Can，CanIf_, Os_"}),
    ));
    click(&mut a, &old);
    assert_eq!(
        buckets(&a),
        [
            ("Can".into(), 2, false),
            ("CanIf_".into(), 1, false),
            ("Os_".into(), 1, false),
            ("Other".into(), 1, false)
        ]
    );
    let mut saved = json!(a.options);
    let old = saved.as_object_mut().unwrap();
    old.remove("group_by");
    old.remove("prefixes");
    let config: crate::app::GraphOptions = serde_json::from_value(saved).unwrap();
    assert_eq!(config.group_by, GroupBy::None);
    assert!(config.prefixes.is_empty());
}
#[test]
fn group_fold_preserves_tree_sites_and_closes_hidden_eye() {
    let mut a = groups_fixture();
    click(&mut a, "expand-all");
    finish(&mut a);
    let count = a.graph.nodes.len();
    assert!(a.graph.nodes.iter().any(|n| n.looped));
    let root = a.graph.roots[1][0];
    let child = a.graph.nodes[root].children[0];
    eye(&mut a, child);
    click(&mut a, "graph-group-file");
    assert!(a.previewing(Some(child)));
    let key = buckets(&a).iter().position(|v| v.2).unwrap();
    toggle(&mut a, key);
    assert!(a.preview.is_none());
    toggle(&mut a, key);
    assert!(
        a.grouped(Direction::Out)
            .rows
            .contains(&GroupRow::Node(child))
    );
    click(&mut a, "groups-close");
    assert_eq!(a.graph.nodes.len(), count);
    assert!(a.graph.nodes[root].expanded);
    click(&mut a, "collapse-all");
    assert_eq!(a.grouped(Direction::Out).rows.len(), 8);
    assert!(buckets(&a).iter().all(|b| b.2));
    click(&mut a, "expand-all");
    finish(&mut a);
    assert_eq!(a.graph.nodes.len(), count);
    for w in [256, 336, 624] {
        a.width = w;
        let g = current_diagram(&a);
        assert!(
            g["hotspots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"].as_str().unwrap().starts_with("bucket-"))
        );
        click(&mut a, "layout");
        assert!(json!(crate::ui::render(&a)).to_string().contains("bucket-"));
        click(&mut a, "layout");
    }
    click(&mut a, "graph-group-none");
    assert_eq!(a.graph.nodes.len(), count);
    assert!(a.locked);
}
#[test]
fn grouping_with_delayed_conditions_and_filters() {
    let mut a = groups_fixture();
    click(&mut a, "graph-group-dir");
    toggle(&mut a, 1);
    click(&mut a, "profile-link");
    finish(&mut a);
    assert!(buckets(&a)[1].2);
    a.options.exclude = "CanIf*, Os*, Bare".into();
    a.rebuild_graph();
    assert_eq!(buckets(&a), [("port".into(), 2, true)]);
    click(&mut a, "incoming");
    assert!(a.grouped(Direction::Out).rows.is_empty());
    click(&mut a, "outgoing");
    assert_eq!(a.grouped(Direction::Out).groups[0].sites, 2);
    assert!(a.locked);
}
#[test]
fn narrow_grouped_chart_uses_space_released_by_folded_side() {
    let mut a = groups_fixture();
    click(&mut a, "maximize-graph");
    click(&mut a, "graph-group-dir");
    click(&mut a, "groups-open");
    for n in 0..a.grouped(Direction::In).groups.len() {
        let id = a.grouped(Direction::In).id(&a, Direction::In, n);
        click(&mut a, &id);
    }
    for w in [256, 336] {
        a.width = w;
        a.height = 950;
        let mut visible = visible_cards(&current_diagram(&a));
        visible.sort_unstable();
        assert_eq!(visible, a.graph.roots[1]);
    }
}

#[test]
fn paged_projection_preserves_every_caller_and_hotspot() {
    let mut a = App::default();
    a.opened = true;
    let mut text = "void Run(){}\n".to_string();
    for i in 0..521 {
        text.push_str(&format!("void Mod{}_Job{i}(){{ Run(); Run(); }}\n", i % 11));
    }
    a.docs.insert(1, Doc::new("D:/work/many.c", "c", text, 1));
    a.active = Some((1, 1, 6));
    a.refresh();
    click(&mut a, "incoming");
    click(&mut a, "graph-group-prefix");
    // A folded projection has just 11 rows. Trace still pages the full 521.
    click(&mut a, "trace");
    let next = format!("left-{}-48", a.epoch);
    click(&mut a, &next);
    assert_eq!(a.offsets[0], 48);
    assert!(
        json!(crate::ui::render(&a))
            .to_string()
            .contains("Mod4_Job48")
    );
    click(&mut a, "trace");
    click(&mut a, "close");
    for width in [256, 336, 624] {
        a.width = width;
        click(&mut a, "groups-open");
        let groups = a.grouped(Direction::In);
        assert_eq!(groups.groups.len(), 11);
        assert_eq!(groups.groups.iter().map(|g| g.sites).sum::<usize>(), 1042);
        let mut seen = vec![];
        loop {
            let diagram = current_diagram(&a);
            seen.extend(visible_cards(&diagram));
            assert!(seen.len() <= 521 && serde_json::to_vec(&diagram).unwrap().len() < 4 << 20);
            let Some(next) = diagram["hotspots"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["tooltip"] == "Next group")
            else {
                break;
            };
            click(&mut a, next["id"].as_str().unwrap());
            a.outbox.clear();
        }
        seen.sort_unstable();
        assert_eq!(seen, a.graph.roots[0]);
    }
}
