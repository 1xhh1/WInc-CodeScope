//! Per-workspace reading state. No source text or permission grants.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

#[derive(Default)]
pub struct Project {
    pub bookmarks: Vec<Place>,
    pub tags: Vec<Tag>,
    pub due: Option<Instant>,
    loaded: bool,
    pub failed: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Tag {
    pub place: Place,
    pub text: String,
}
#[derive(Serialize, Deserialize)]
struct Stored {
    format: u32,
    root: PathBuf,
    history: Vec<Place>,
    bookmarks: Vec<Place>,
    #[serde(default)]
    tags: Vec<Tag>,
    options: GraphOptions,
    profiles: [String; 3],
    selected: usize,
    linked: bool,
    on_save: bool,
}
const LIMIT: u64 = 1024 * 1024;
impl App {
    pub(super) fn restore_project(&mut self) {
        if self.project.loaded || !self.index.authorized {
            return;
        }
        let Some(path) = self.index.settings_path() else {
            return;
        };
        self.project.loaded = true;
        let Ok(file) = fs::File::open(path) else {
            return;
        };
        let mut bytes = vec![];
        self.project.failed = true;
        if file.take(LIMIT + 1).read_to_end(&mut bytes).is_err() || bytes.len() > LIMIT as usize {
            return;
        }
        let Ok(state) = serde_json::from_slice::<Stored>(&bytes) else {
            return;
        };
        if state.format != 1
            || Some(&state.root) != self.index.root.as_ref()
            || state.history.len() > 160
            || state.bookmarks.len() > 100
            || state.tags.len() > 200
            || state.selected >= 3
            || state.options.levels > 3
            || state.options.exclude.len() > 2048
            || state
                .profiles
                .iter()
                .any(|f| crate::preproc::flags(f).is_none())
            || state
                .tags
                .iter()
                .any(|tag| tag.text.len() > 2048 || tag.text.contains(['\0', '\n', '\r']))
            || state
                .history
                .iter()
                .chain(&state.bookmarks)
                .chain(state.tags.iter().map(|tag| &tag.place))
                .any(|p| {
                    p.line == 0
                        || p.column == 0
                        || p.line > MAX_TEXT + 1
                        || p.column > MAX_TEXT + 1
                        || p.name.len() > 1024
                        || p.name.contains(['\n', '\r', '\0'])
                        || !self.index.includes(&p.path)
                })
        {
            return;
        }
        self.project.failed = false;
        self.project.bookmarks = state.bookmarks;
        self.project.tags = state.tags;
        self.options = state.options;
        self.profiles.values = state.profiles;
        self.profiles.selected = state.selected;
        self.profiles.linked = state.linked;
        self.defines
            .clone_from(&self.profiles.values[state.selected]);
        self.index.on_save = state.on_save;
        self.trail = Trail::default();
        for p in state.history {
            self.trail.visit(&p);
        }
    }
    pub(super) fn changed_project(&mut self) {
        if self.project.loaded && !self.project.failed {
            self.project.due = Some(Instant::now() + Duration::from_millis(240));
        }
    }
    pub fn save_project(&mut self) {
        if self.project.due.take().is_none() || !self.project.loaded || !self.index.authorized {
            return;
        }
        if self.write_project().is_err() {
            self.project.failed = true;
        }
    }
    fn write_project(&self) -> std::io::Result<()> {
        let Some(path) = self.index.settings_path() else {
            return Ok(());
        };
        let Some(root) = self.index.root.clone() else {
            return Ok(());
        };
        let state = Stored {
            format: 1,
            root,
            history: self
                .trail
                .past
                .iter()
                .filter(|p| self.index.includes(&p.path))
                .cloned()
                .collect(),
            bookmarks: self.project.bookmarks.clone(),
            tags: self.project.tags.clone(),
            options: self.options.clone(),
            profiles: self.profiles.values.clone(),
            selected: self.profiles.selected,
            linked: self.profiles.linked,
            on_save: self.index.on_save,
        };
        let data = serde_json::to_vec(&state)?;
        if data.len() > LIMIT as usize {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        fs::create_dir_all(path.parent().unwrap())?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp = path.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let result = file.write_all(&data);
        drop(file);
        if let Err(e) = result.and_then(|_| fs::rename(&tmp, &path)) {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn bookmark_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
            "bookmark" => {
                if let Some(center) = self.graph.center.clone() {
                    if let Some(i) = self.project.bookmarks.iter().position(|p| p.same(&center)) {
                        self.project.bookmarks.remove(i);
                    } else if self.project.bookmarks.len() < 100 {
                        self.project.bookmarks.push(center);
                    } else {
                        self.send("winc/notify",json!({"message":self.lang.text("100 bookmarks saved. Remove one first.","书签已达 100 条，请先移除一条。")}));
                    }
                }
            }
            "bookmarks" => {
                if let Some(i) = p["item"].as_str().and_then(|v| v.parse::<usize>().ok())
                    && let Some(saved) = self.project.bookmarks.get(i).cloned()
                {
                    let target = self
                        .index
                        .search(&self.docs)
                        .find(&saved)
                        .map(|f| f.place)
                        .unwrap_or(saved);
                    self.project.bookmarks[i] = target.clone();
                    self.changed_project();
                    self.open_hit(Hit::local(target));
                }
                return true;
            }
            "clear-bookmarks" => self.project.bookmarks.clear(),
            _ => return false,
        }
        self.changed_project();
        self.render();
        true
    }
    pub(super) fn tag_click(&mut self, id: &str, p: &Value) -> bool {
        if id == "tags" {
            let opening = !self.show_tags;
            self.show_tags = opening;
            if opening {
                self.tag_target = self.graph.center.clone();
                self.tag_draft = self
                    .tag_target
                    .as_ref()
                    .and_then(|place| self.project.tags.iter().find(|tag| tag.place.same(place)))
                    .map(|tag| tag.text.clone())
                    .unwrap_or_default();
            }
            self.render();
            return true;
        }
        if id == "tag-save" {
            self.save_tag();
            return true;
        }
        if id == "clear-tags" {
            self.project.tags.clear();
            self.tag_draft.clear();
            self.tag_target = self.graph.center.clone();
            self.changed_project();
            self.render();
            return true;
        }
        if let Some(i) = id
            .strip_prefix("tag-open-")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let Some(tag) = self.project.tags.get(i).cloned() {
                self.open_hit(Hit::local(tag.place));
            }
            return true;
        }
        if let Some(i) = id
            .strip_prefix("tag-edit-")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let Some(tag) = self.project.tags.get(i) {
                self.tag_target = Some(tag.place.clone());
                self.tag_draft = tag.text.clone();
                self.show_tags = true;
                self.render();
            }
            return true;
        }
        if let Some(i) = id
            .strip_prefix("tag-delete-")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if i < self.project.tags.len() {
                self.project.tags.remove(i);
                self.changed_project();
                self.render();
            }
            return true;
        }
        if id == "tag-list" {
            if let Some(i) = p["item"].as_str().and_then(|s| s.parse::<usize>().ok())
                && let Some(tag) = self.project.tags.get(i).cloned()
            {
                self.open_hit(Hit::local(tag.place));
            }
            return true;
        }
        false
    }
    pub(super) fn save_tag(&mut self) {
        let text = self.tag_draft.trim().to_owned();
        let Some(place) = self
            .tag_target
            .clone()
            .or_else(|| self.graph.center.clone())
        else {
            self.send(
                "winc/notify",
                serde_json::json!({"message":self.lang.text("Open a function before adding a note.", "请先打开一个函数再添加笔记。")}),
            );
            return;
        };
        if text.is_empty() {
            self.send(
                "winc/notify",
                serde_json::json!({"message":self.lang.text("Enter note text first.", "请先输入笔记内容。")}),
            );
            return;
        }
        if text.contains(['\0', '\n', '\r']) {
            self.send(
                "winc/notify",
                serde_json::json!({"message":self.lang.text("Notes must fit on one line.", "笔记只能保存为单行文本。")}),
            );
            return;
        }
        if let Some(tag) = self
            .project
            .tags
            .iter_mut()
            .find(|tag| tag.place.same(&place))
        {
            tag.text = text;
        } else if self.project.tags.len() < 200 {
            self.project.tags.push(Tag { place, text });
        } else {
            self.send(
                "winc/notify",
                serde_json::json!({"message":self.lang.text("200 notes saved. Remove one first.", "笔记已达到 200 条，请先删除一条。")}),
            );
            return;
        }
        self.changed_project();
        self.tag_target = self.graph.center.clone();
        self.tag_draft.clear();
        self.render();
    }
}
