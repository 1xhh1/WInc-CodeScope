//! Per-workspace reading state. No source text or permission grants.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

#[derive(Default)]
pub struct Project {
    pub bookmarks: Vec<Place>,
    pub due: Option<Instant>,
    loaded: bool,
    pub failed: bool,
}
#[derive(Serialize, Deserialize)]
struct Stored {
    format: u32,
    root: PathBuf,
    history: Vec<Place>,
    bookmarks: Vec<Place>,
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
            || state.selected >= 3
            || state.options.levels > 3
            || state.options.exclude.len() > 2048
            || state
                .profiles
                .iter()
                .any(|f| crate::preproc::flags(f).is_none())
            || state.history.iter().chain(&state.bookmarks).any(|p| {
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
            "unbookmark" => {
                let Some(i) = p["item"].as_str().and_then(|v| v.parse::<usize>().ok()) else {
                    return true;
                };
                if i < self.project.bookmarks.len() {
                    self.project.bookmarks.remove(i);
                }
            }
            "clear-bookmarks" => self.project.bookmarks.clear(),
            _ => return false,
        }
        self.changed_project();
        self.render();
        true
    }
}
