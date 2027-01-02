//! Named graph snapshots use source identities. Bookmarks remain live workspace
//! records so resuming an older session never rolls back notes or deletions.
use super::*;
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 12;
#[derive(Default)]
pub struct Scenes {
    pub items: Vec<Scene>,
    pub open: bool,
    pub removing: Option<usize>,
    pub replacing: Option<usize>,
    pub details: Option<usize>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub center: Place,
    pub cursor: Option<Place>,
    pub focus: Option<Direction>,
    pub locked: bool,
    pub list: bool,
    pub trace: bool,
    pub chain: Vec<Place>,
    pub direction: Option<Direction>,
    pub options: GraphOptions,
    pub linked: bool,
    pub profile: usize,
    pub flags: String,
    pub expanded: Vec<(Direction, Vec<Place>)>,
    pub bookmarks: Vec<Place>,
}
impl Scene {
    pub(super) fn valid(&self, index: &Index) -> bool {
        let valid = |p: &Place| {
            (1..=MAX_TEXT + 1).contains(&p.line)
                && (1..=MAX_TEXT + 1).contains(&p.column)
                && p.name.len() <= 1024
                && !p.name.contains(['\n', '\r', '\0'])
                && index.includes(&p.path)
        };
        !self.name.trim().is_empty()
            && self.name.chars().count() <= 64
            && !self.name.chars().any(char::is_control)
            && self.profile < 3
            && crate::preproc::flags(&self.flags).is_some()
            && self.options.levels <= 3
            && self.options.max_depth <= MAX_DEPTH
            && self.options.exclude.len() <= 2048
            && self.options.file_filter.len() <= 1024
            && self.options.prefixes.len() <= 1024
            && valid(&self.center)
            && self.cursor.as_ref().is_none_or(valid)
            && self.chain.len() <= MAX_DEPTH
            && self.chain.iter().all(valid)
            && self.expanded.len() <= MAX_BRANCHES
            && self.expanded.iter().all(|(_, path)| {
                !path.is_empty() && path.len() <= MAX_DEPTH && path.iter().all(valid)
            })
            && self.bookmarks.len() <= 200
            && self.bookmarks.iter().all(valid)
    }
}
impl App {
    fn scene_error(&mut self, en: &'static str, zh: &'static str) {
        self.send("winc/notify", json!({"message":self.lang.text(en,zh)}));
    }
    fn snapshot_scene(&self) -> Option<Scene> {
        let center = self.graph.center.clone()?;
        let mut expanded = vec![];
        for dir in BOTH {
            for i in crate::diagram::visible_nodes(&self.graph, dir) {
                let b = &self.graph.nodes[i];
                // Saving the deepest open paths also saves each parent.
                if b.expanded
                    && !b
                        .children
                        .iter()
                        .any(|&child| self.graph.nodes[child].expanded)
                {
                    expanded.push((dir, self.graph.branch_path(i)));
                }
            }
        }
        Some(Scene {
            name: center.name.chars().take(64).collect(),
            center,
            cursor: None,
            focus: self.focus,
            locked: self.locked,
            list: self.show_list,
            trace: self.trace.active,
            chain: self
                .trace_path()
                .iter()
                .map(|&i| self.graph.nodes[i].hit.place.clone())
                .collect(),
            direction: self.trace.direction,
            options: self.options.clone(),
            linked: self.profiles.linked,
            profile: self.profiles.selected,
            flags: self.defines.clone(),
            expanded,
            bookmarks: self
                .project
                .bookmarks
                .iter()
                .map(|b| b.place.clone())
                .collect(),
        })
    }
    // Query at the save gesture. With live following off, the last graph cursor
    // and the last bookmark request may both point to a different document.
    pub(super) fn capture_scene(&mut self, mut scene: Scene, r: &Value) {
        if !self.opened || self.task != Task::Bookmarks || !self.can_store() {
            return;
        }
        let selection = &r["selections"][0];
        let point = if selection["reversed"] == true {
            &selection["start"]
        } else {
            &selection["end"]
        };
        if let Some((line, column)) = coords(point)
            && let Some(mut d) = Doc::from(r)
            && self.index.includes(&d.path)
            && d.offset(line, column).is_some()
        {
            d.parse();
            if scene.locked
                || d.enclosing(line, column)
                    .is_some_and(|f| f.place.same(&scene.center))
            {
                scene.cursor = Some(Place {
                    path: d.path.clone(),
                    line,
                    column,
                    name: d
                        .word_offset(line, column)
                        .map(|(word, _)| word.to_owned())
                        .unwrap_or_default(),
                });
            }
        }
        self.ask("winc/showInput",json!({"title":self.lang.text("Name this reading session","为阅读现场命名"),"value":scene.name}),Waiting::Scene(Box::new(scene)));
    }
    fn can_store(&self) -> bool {
        self.project.loaded && self.index.authorized && !self.project.failed && !self.index.denied
    }
    fn store_scenes(&mut self, items: Vec<Scene>) -> bool {
        if !self.can_store() {
            self.scene_error("Workspace storage unavailable.", "工作区设置不可用。");
            return false;
        }
        let old = std::mem::replace(&mut self.scenes.items, items);
        if self.write_project().is_err() {
            self.scenes.items = old;
            self.scene_error(
                "Cannot save this session. Check storage or reduce expanded branches.",
                "保存失败，请检查存储空间或减少展开分支。",
            );
            return false;
        }
        self.project.due = None;
        self.scenes.removing = None;
        self.scenes.details = None;
        self.scenes.replacing = None;
        self.scenes.open = true;
        true
    }
    pub(super) fn name_scene(&mut self, mut scene: Scene, r: &Value) {
        if !self.opened || self.task != Task::Bookmarks {
            return;
        }
        let Some(name) = r["value"].as_str() else {
            return;
        };
        scene.name = name.trim().to_string();
        if !scene.valid(&self.index)
            || self.scenes.items.len() >= LIMIT
            || self.scenes.items.iter().any(|s| s.name == scene.name)
        {
            self.scene_error(
                "Use a unique name (1–64 characters). Up to 12 sessions.",
                "请输入不重复的名称（1–64 字符），最多保存 12 个现场。",
            );
            return;
        }
        let mut items = self.scenes.items.clone();
        items.insert(0, scene);
        self.store_scenes(items);
        self.render();
    }
    fn resume_scene(&mut self, s: Scene) {
        if !self.can_store() || !s.valid(&self.index) {
            return;
        }
        if let Some(p) = &s.cursor
            && !p.same(&s.center)
            && by_path(&self.docs, &p.path).is_none()
        {
            self.ask(
                "winc/readFile",
                json!({"path":p.path,"unsaved":true}),
                Waiting::SceneCursor(Box::new(s)),
            );
        } else {
            self.apply_scene(s, None);
        }
    }

    pub(super) fn resume_reply(&mut self, s: Scene, r: &Value) {
        if self.task != Task::Bookmarks || !self.opened || !self.scenes.open {
            return;
        }
        let doc = s.cursor.as_ref().and_then(|p| {
            let text = r["text"].as_str().filter(|text| text.len() <= MAX_TEXT)?;
            let mut doc = Doc::new(
                &p.path,
                crate::index::language(std::path::Path::new(&p.path))?,
                text.trim_start_matches('\u{feff}').into(),
                0,
            );
            doc.parse();
            Some(doc)
        });
        self.apply_scene(s, doc.as_ref());
    }
    fn apply_scene(&mut self, s: Scene, loaded: Option<&Doc>) {
        if !self.can_store() || !s.valid(&self.index) {
            return;
        }
        self.parse_dirty();
        let search = self.index.search(&self.docs);
        let resolve = |p: &Place| {
            let f = search.find(p)?;
            if !f.place.same(p)
                && search
                    .definitions(p)
                    .iter()
                    .filter(|x| same_path(&x.path, &p.path))
                    .count()
                    != 1
            {
                return None;
            }
            Some(f.place)
        };
        let Some(center) = resolve(&s.center) else {
            self.scene_error(
                "Center unavailable. Refresh the index or open the original file.",
                "找不到原中心函数，请更新索引或打开原文件。",
            );
            return;
        };
        let mut restore = Vec::new();
        for (dir, path) in s.expanded {
            let mut resolved: Vec<_> = path.iter().rev().map_while(resolve).collect();
            resolved.reverse();
            if !resolved.is_empty() {
                restore.push((dir, resolved));
            }
        }
        let chain = s.chain.iter().map_while(resolve).collect();
        let cursor = s
            .cursor
            .filter(|p| {
                let Some(d) = by_path(&self.docs, &p.path).or(loaded) else {
                    return false;
                };
                d.offset(p.line, p.column).is_some()
                    && (p.name.is_empty()
                        || d.word_offset(p.line, p.column)
                            .is_some_and(|(w, _)| w == p.name))
            })
            .unwrap_or_else(|| center.clone());
        self.switch_task(Task::Calls);
        self.panel = Panel::Split;
        self.locked = s.locked;
        self.focus = s.focus;
        self.show_list = s.list;
        self.options = s.options;
        self.groups.set_all(false);
        self.positions = Default::default();
        self.options.visible = false;
        self.profiles.selected = s.profile;
        self.profiles.linked = s.linked;
        self.defines = s.flags;
        self.profiles.values[s.profile].clone_from(&self.defines);
        self.branch_version = None;
        self.inspect_macros(None, true);
        self.update_conditions();
        self.pending
            .retain(|_, w| !matches!(w, Waiting::Editor | Waiting::Defines));
        self.deadline = None;
        self.snapshot_needed = false;
        self.force = false;
        self.reset_graph(Some(center.clone()));
        self.restore = restore;
        self.graph.expansion = Expansion::Manual;
        self.trace = Trace {
            active: s.trace,
            path: chain,
            direction: s.direction,
        };
        self.trail.visit(&center);
        self.changed_project();
        self.start_query(center, None, false);
        self.jump(cursor);
    }
    pub(super) fn scene_click(&mut self, id: &str) -> bool {
        if self.task != Task::Bookmarks || !(id == "scenes" || id.starts_with("scene-")) {
            return false;
        }
        self.pending.retain(|_, w| {
            !matches!(
                w,
                Waiting::SceneCursor(_) | Waiting::SceneCapture(_) | Waiting::Scene(_)
            )
        });
        let removing = self.scenes.removing.take();
        let replacing = self.scenes.replacing.take();
        match id {
            "scenes" => self.scenes.open = true,
            "scene-close" => self.scenes.open = false,
            "scene-save" => {
                if !self.can_store() {
                    self.scene_error(
                        "Open a writable workspace first.",
                        "请先打开可保存设置的工作区。",
                    );
                    return true;
                }
                if self.scenes.items.len() >= LIMIT {
                    self.scene_error(
                        "Remove a session before adding another.",
                        "已满 12 个现场，请先移除一个。",
                    );
                    return true;
                }
                if self.loading || self.graph.expanding.is_some() || self.profiles.due.is_some() {
                    self.scene_error(
                        "Wait for the graph to finish loading.",
                        "请等待调用图加载完成。",
                    );
                    return true;
                }
                if let Some(scene) = self.snapshot_scene() {
                    self.ask(
                        "winc/getEditor",
                        json!({"text":true}),
                        Waiting::SceneCapture(Box::new(scene)),
                    );
                }
                return true;
            }
            _ if self.scenes.open => {
                if let Some((action, i)) = id.rsplit_once('-')
                    && let Ok(i) = i.parse::<usize>()
                    && let Some(scene) = self.scenes.items.get(i).cloned()
                {
                    match action {
                        "scene-remove" => self.scenes.removing = Some(i),
                        "scene-delete" if removing == Some(i) => {
                            let mut items = self.scenes.items.clone();
                            items.remove(i);
                            self.store_scenes(items);
                        }
                        "scene-details" => {
                            self.scenes.details = (self.scenes.details != Some(i)).then_some(i);
                        }
                        "scene-resume" if self.profiles.values[scene.profile] != scene.flags => {
                            self.scenes.replacing = Some(i);
                        }
                        "scene-resume" => {
                            self.resume_scene(scene);
                            return true;
                        }
                        "scene-confirm" if replacing == Some(i) => {
                            self.resume_scene(scene);
                            return true;
                        }
                        _ => {}
                    }
                }
            }
            _ => return true,
        }
        self.render();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut a = App::default();
        let mut d = Doc::new(
            r"D:\repo\main.c",
            "c",
            "void leaf(void){}\nvoid run(void){ leaf(); }".into(),
            1,
        );
        d.parse();
        a.graph.center = Some(d.functions[1].place.clone());
        a.docs.insert(1, d);
        a.index.set_root(Some(r"D:\repo".into()));
        a.index.authorized = true;
        a.task = Task::Bookmarks;
        a.opened = true;
        a.scenes.open = true;
        a
    }

    #[test]
    fn damaged_positions_names_paths_and_profile_indices_are_rejected() {
        let a = app();
        let scene = a.snapshot_scene().unwrap();
        assert!(scene.valid(&a.index));
        for name in ["", "   ", "first\nsecond", &"读".repeat(65)] {
            assert!(
                !Scene {
                    name: name.into(),
                    ..scene.clone()
                }
                .valid(&a.index)
            );
        }
        assert!(
            !Scene {
                profile: 3,
                ..scene.clone()
            }
            .valid(&a.index)
        );
        assert!(
            !Scene {
                flags: "-D?=".into(),
                ..scene.clone()
            }
            .valid(&a.index)
        );
        let mut other = scene.center.clone();
        other.path = r"D:\repo\..\outside.c".into();
        assert!(
            !Scene {
                cursor: Some(other),
                ..scene.clone()
            }
            .valid(&a.index)
        );
        assert!(
            !Scene {
                expanded: vec![(Direction::Out, vec![])],
                ..scene
            }
            .valid(&a.index)
        );
    }

    #[test]
    fn duplicate_and_full_sessions_do_not_write_or_replace() {
        let mut a = app();
        let scene = a.snapshot_scene().unwrap();
        a.scenes.items.push(scene.clone());
        a.name_scene(scene.clone(), &json!({"value":" run "}));
        assert_eq!(a.scenes.items.len(), 1);
        a.scenes.items = vec![scene.clone(); LIMIT];
        a.name_scene(scene, &json!({"value":"new"}));
        assert_eq!(a.scenes.items.len(), LIMIT);
        assert_eq!(
            a.outbox
                .iter()
                .filter(|r| r["method"] == "winc/notify")
                .count(),
            2
        );
    }

    #[test]
    fn changed_profile_needs_confirmation_and_cancel_is_non_destructive() {
        let mut a = app();
        let mut scene = a.snapshot_scene().unwrap();
        scene.flags = "RPM=1".into();
        a.scenes.items.push(scene);
        a.profiles.values[0] = "RPM=2".into();
        a.scene_click("scene-resume-0");
        assert_eq!(a.scenes.replacing, Some(0));
        a.scene_click("scene-cancel");
        a.scene_click("scene-confirm-0");
        assert_eq!(a.profiles.values[0], "RPM=2");
        assert_eq!(a.task, Task::Bookmarks);
    }

    #[test]
    fn restore_graph_and_trace_preserves_latest_bookmark_note() {
        let mut a = app();
        let p = a.graph.center.clone().unwrap();
        a.project.bookmarks.push(Bookmark {
            place: p.clone(),
            note: "old".into(),
            anchor: String::new(),
            moved: false,
        });
        let mut scene = a.snapshot_scene().unwrap();
        scene.trace = true;
        scene.locked = true;
        scene.direction = Some(Direction::Out);
        scene.chain = vec![a.docs[&1].functions[0].place.clone()];
        scene.focus = Some(Direction::Out);
        scene.options.hide_generated = true;
        scene.profile = 2;
        scene.flags = "DEBUG=1".into();
        a.project.bookmarks[0].note = "updated".into();
        a.scenes.items.push(scene);
        a.scene_click("scene-details-0");
        assert!(
            serde_json::to_string(&crate::ui::render(&a))
                .unwrap()
                .contains("updated")
        );
        a.project.loaded = true;
        a.scene_click("scene-resume-0");
        a.scene_click("scene-confirm-0");
        assert_eq!(a.task, Task::Calls);
        assert!(a.locked && a.trace.active && a.options.hide_generated);
        assert_eq!(a.profiles.values[2], "DEBUG=1");
        assert_eq!(a.focus, Some(Direction::Out));
        assert_eq!(a.trace_path().len(), 1);
        assert_eq!(a.project.bookmarks[0].note, "updated");
    }

    #[test]
    fn missing_center_and_late_foreign_snapshot_never_jump() {
        let mut a = app();
        let mut s = a.snapshot_scene().unwrap();
        a.project.loaded = true;
        s.center.name = "removed".into();
        a.resume_scene(s);
        assert!(a.outbox.iter().any(|r| r["method"] == "winc/notify"));
        let mut s = a.snapshot_scene().unwrap();
        s.cursor = Some(Place {
            path: r"D:\repo\other.c".into(),
            line: 1,
            column: 5,
            name: "rpm".into(),
        });
        s.locked = true;
        a.resume_scene(s);
        assert!(a.outbox.iter().any(|r| r["method"] == "winc/readFile"));
        a.switch_task(Task::Analysis);
        assert!(
            !a.pending
                .values()
                .any(|w| matches!(w, Waiting::SceneCursor(_)))
        );
        assert!(!a.outbox.iter().any(|r| r["method"] == "winc/openFile"));
    }
}
