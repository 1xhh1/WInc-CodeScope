//! Per-workspace reading state. No source text or permission grants.
use super::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

const MAX_BOOKMARKS: usize = 200;
const NOTE_LIMIT: usize = 2048;

#[derive(Default)]
pub struct Project {
    pub bookmarks: Vec<Bookmark>,
    pub due: Option<Instant>,
    loaded: bool,
    pub failed: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub place: Place,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub anchor: String,
    #[serde(skip)]
    pub moved: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct BookmarkAnchor {
    path: String,
    line: usize,
    column: usize,
    anchor: String,
}
#[derive(Serialize, Deserialize)]
struct BookmarkFile {
    version: u32,
    bookmarks: Vec<Bookmark>,
}
const ANCHOR_LIMIT: usize = 240;

fn clean_anchor(line: &str) -> String {
    line.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(ANCHOR_LIMIT)
        .collect()
}
// Notes used to be stored separately from plain function bookmarks. Keep
// reading and writing that shape so existing project preferences survive and
// older releases can still open the file.
#[derive(Serialize, Deserialize)]
struct Tag {
    place: Place,
    text: String,
}
#[derive(Serialize, Deserialize)]
struct Stored {
    format: u32,
    root: PathBuf,
    history: Vec<Place>,
    bookmarks: Vec<Place>,
    #[serde(default)]
    tags: Vec<Tag>,
    #[serde(default)]
    bookmark_anchors: Vec<BookmarkAnchor>,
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
            || state.bookmarks.len() > MAX_BOOKMARKS
            || state.tags.len() > MAX_BOOKMARKS
            || state.selected >= 3
            || state.options.levels > 3
            || state.options.max_depth > 8
            || state.options.exclude.len() > 2048
            || state.options.file_filter.len() > 1024
            || state
                .profiles
                .iter()
                .any(|f| crate::preproc::flags(f).is_none())
            || state
                .tags
                .iter()
                .any(|tag| tag.text.len() > NOTE_LIMIT || tag.text.contains(['\0', '\n', '\r']))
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
        let pending = std::mem::take(&mut self.project.bookmarks);
        let mut bookmarks: Vec<Bookmark> = state
            .bookmarks
            .into_iter()
            .map(|place| Bookmark {
                place,
                note: String::new(),
                anchor: String::new(),
                moved: false,
            })
            .collect();
        for tag in state.tags {
            if let Some(bookmark) = bookmarks.iter_mut().find(|b| b.place.same(&tag.place)) {
                bookmark.note = tag.text;
            } else if bookmarks.len() < MAX_BOOKMARKS {
                bookmarks.push(Bookmark {
                    place: tag.place,
                    note: tag.text,
                    anchor: String::new(),
                    moved: false,
                });
            }
        }
        for anchor in state.bookmark_anchors {
            if anchor.anchor.len() > ANCHOR_LIMIT
                || anchor.anchor.chars().any(|c| c.is_control())
                || !self.index.includes(&anchor.path)
            {
                continue;
            }
            if let Some(bookmark) = bookmarks.iter_mut().find(|b| {
                b.place.line == anchor.line
                    && b.place.column == anchor.column
                    && same_path(&b.place.path, &anchor.path)
            }) {
                bookmark.anchor = anchor.anchor;
            }
        }
        for bookmark in &pending {
            if let Some(existing) = bookmarks.iter_mut().find(|b| b.place.same(&bookmark.place)) {
                if !bookmark.note.is_empty() {
                    existing.note.clone_from(&bookmark.note);
                }
                if !bookmark.anchor.is_empty() {
                    existing.anchor.clone_from(&bookmark.anchor);
                }
            } else if bookmarks.len() < MAX_BOOKMARKS {
                bookmarks.push(bookmark.clone());
            }
        }
        self.project.bookmarks = bookmarks;
        if !pending.is_empty() {
            self.changed_project();
        }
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
            bookmarks: self
                .project
                .bookmarks
                .iter()
                .map(|b| b.place.clone())
                .collect(),
            tags: self
                .project
                .bookmarks
                .iter()
                .filter(|b| !b.note.is_empty())
                .map(|b| Tag {
                    place: b.place.clone(),
                    text: b.note.clone(),
                })
                .collect(),
            bookmark_anchors: self
                .project
                .bookmarks
                .iter()
                .filter(|b| !b.anchor.is_empty())
                .map(|b| BookmarkAnchor {
                    path: b.place.path.clone(),
                    line: b.place.line,
                    column: b.place.column,
                    anchor: b.anchor.clone(),
                })
                .collect(),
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
    pub(super) fn bookmark_has_draft(&self) -> bool {
        let saved = self
            .bookmark_target
            .as_ref()
            .and_then(|t| self.project.bookmarks.iter().find(|b| b.place.same(t)));
        self.bookmark_draft != saved.map_or("", |b| b.note.as_str())
    }
    pub fn bookmark_busy(&self) -> bool {
        self.pending
            .values()
            .any(|w| matches!(w, Waiting::Bookmark { .. }))
    }
    fn bookmark_notice(&mut self, message: &str) {
        self.send("winc/notify", json!({"message": message}));
    }
    pub(super) fn request_bookmark(&mut self, action: BookmarkAction) {
        self.ask(
            "winc/getEditor",
            json!({"text":false}),
            Waiting::Bookmark {
                action,
                full: false,
            },
        );
    }
    fn bookmark_failed(&mut self, action: BookmarkAction) {
        if !matches!(action, BookmarkAction::Refresh) {
            self.bookmark_notice(self.lang.text(
                "Place the cursor in a local workspace file to bookmark it.",
                "请先将光标放在工作区的源码文件中再添加书签。",
            ));
        }
        self.render();
    }
    fn clean_note(text: &str) -> String {
        text.chars()
            .filter(|c| !matches!(c, '\0' | '\n' | '\r'))
            .take(NOTE_LIMIT)
            .collect::<String>()
            .trim()
            .to_owned()
    }
    fn save_bookmark_note(&mut self, place: Place, note: String, anchor: String) {
        if let Some(bookmark) = self
            .project
            .bookmarks
            .iter_mut()
            .find(|b| b.place.same(&place))
        {
            bookmark.note = note;
            if !anchor.is_empty() {
                bookmark.anchor = anchor;
            }
            bookmark.moved = false;
        } else if self.project.bookmarks.len() < MAX_BOOKMARKS {
            self.project.bookmarks.push(Bookmark {
                place,
                note,
                anchor,
                moved: false,
            });
        } else {
            self.bookmark_notice(&localized!(
                self.lang,
                "{MAX_BOOKMARKS} bookmarks saved. Remove one first.",
                "书签已达到 {MAX_BOOKMARKS} 条，请先移除一条。"
            ));
            return;
        }
        self.changed_project();
    }
    pub(super) fn reconcile_bookmarks(&mut self) {
        type Update = (usize, Option<(usize, usize)>, Option<String>, bool);
        let mut updates: Vec<Update> = Vec::new();
        for (i, bookmark) in self.project.bookmarks.iter().enumerate() {
            let Some(doc) = by_path(&self.docs, &bookmark.place.path) else {
                continue;
            };
            let max = doc.lines.len();
            if bookmark.place.line == 0 || bookmark.place.line > max {
                continue;
            }
            let current = clean_anchor(doc.line(bookmark.place.line));
            if bookmark.anchor.is_empty() {
                if !current.is_empty() {
                    updates.push((i, None, Some(current), false));
                }
                continue;
            }
            if current == bookmark.anchor {
                continue;
            }
            let mut found = None;
            for delta in 1..=300usize {
                for line in [
                    bookmark.place.line.checked_sub(delta),
                    bookmark
                        .place
                        .line
                        .checked_add(delta)
                        .filter(|&line| line <= max),
                ]
                .into_iter()
                .flatten()
                {
                    if clean_anchor(doc.line(line)) == bookmark.anchor {
                        found = Some(line);
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            if let Some(line) = found {
                let text = doc.line(line);
                let column = if !bookmark.place.name.starts_with('L')
                    || !bookmark.place.name[1..].chars().all(|c| c.is_ascii_digit())
                {
                    text.find(&bookmark.place.name)
                        .map(|byte| text[..byte].chars().count() + 1)
                        .unwrap_or(bookmark.place.column.min(text.chars().count() + 1))
                } else {
                    bookmark.place.column.min(text.chars().count() + 1)
                };
                updates.push((i, Some((line, column)), None, true));
            } else if !bookmark.place.name.starts_with('L')
                && current.contains(&bookmark.place.name)
            {
                // The same line was edited in place; follow the new text.
                updates.push((i, None, Some(current), false));
            }
        }
        if updates.is_empty() {
            return;
        }
        for (i, position, anchor, moved) in updates {
            let Some(bookmark) = self.project.bookmarks.get_mut(i) else {
                continue;
            };
            if let Some((line, column)) = position {
                bookmark.place.line = line;
                bookmark.place.column = column;
                bookmark.moved = moved;
            }
            if let Some(anchor) = anchor {
                bookmark.anchor = anchor;
            }
        }
        self.changed_project();
    }
    pub(super) fn export_bookmarks(&mut self) {
        let Some(root) = self.index.root.clone() else {
            return;
        };
        let file = BookmarkFile {
            version: 1,
            bookmarks: self.project.bookmarks.clone(),
        };
        let Ok(text) = serde_json::to_string_pretty(&file) else {
            return;
        };
        let path = root.join(".codescope-bookmarks.json");
        let path_text = path.to_string_lossy().into_owned();
        self.ask(
            "winc/writeFile",
            json!({"path": path.to_string_lossy(), "text": text}),
            Waiting::BookmarkExport(path),
        );
        let message = localized!(
            self.lang,
            "Exporting bookmarks to {}",
            "正在导出书签到 {}",
            path_text
        );
        self.bookmark_notice(&message);
    }
    pub(super) fn import_bookmarks(&mut self, text: &str) -> Result<usize, &'static str> {
        let Ok(file) = serde_json::from_str::<BookmarkFile>(text) else {
            return Err(self
                .lang
                .text("Invalid bookmarks file.", "书签文件格式无效。"));
        };
        if file.version != 1 || file.bookmarks.len() > MAX_BOOKMARKS {
            return Err(self
                .lang
                .text("Unsupported bookmarks file.", "不支持的书签文件版本。"));
        }
        let mut imported = 0;
        for mut bookmark in file.bookmarks {
            let place = &mut bookmark.place;
            if place.path.len() > 4096
                || place.name.is_empty()
                || place.name.len() > 1024
                || place.name.contains(['\n', '\r', '\0'])
                || place.line == 0
                || place.column == 0
                || place.line > MAX_TEXT + 1
                || place.column > MAX_TEXT + 1
                || !self.index.includes(&place.path)
            {
                continue;
            }
            bookmark.note = Self::clean_note(&bookmark.note);
            bookmark.anchor = clean_anchor(&bookmark.anchor);
            bookmark.moved = false;
            if let Some(existing) = self
                .project
                .bookmarks
                .iter_mut()
                .find(|b| b.place.same(&bookmark.place))
            {
                if !bookmark.note.is_empty() {
                    existing.note = bookmark.note;
                }
                if !bookmark.anchor.is_empty() {
                    existing.anchor = bookmark.anchor;
                }
                imported += 1;
            } else if self.project.bookmarks.len() < MAX_BOOKMARKS {
                self.project.bookmarks.push(bookmark);
                imported += 1;
            }
        }
        if imported > 0 {
            self.changed_project();
        }
        Ok(imported)
    }
    pub(super) fn bookmark_reply(&mut self, r: &Value, action: BookmarkAction, full: bool) {
        let Some(doc_id) = r["document"].as_u64() else {
            self.bookmark_failed(action);
            return;
        };
        let Some(selection) = r["selections"].as_array().and_then(|s| s.first()) else {
            self.bookmark_failed(action);
            return;
        };
        let point = if selection["reversed"] == true {
            &selection["start"]
        } else {
            &selection["end"]
        };
        let Some((line, column)) = coords(point) else {
            self.bookmark_failed(action);
            return;
        };
        let revision = r["revision"].as_u64();
        let mut path = r["path"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(|p| p.trim_start_matches(r"\\?\").to_owned());
        let known = self
            .docs
            .get(&doc_id)
            .filter(|d| revision.is_none_or(|rev| d.revision == rev));
        let mut local = None;
        if known.is_none() {
            if let Some(text) = r["text"].as_str() {
                if let Some(doc_path) = path
                    .clone()
                    .or_else(|| self.docs.get(&doc_id).map(|d| d.path.clone()))
                {
                    let lang = r["language"]
                        .as_str()
                        .filter(|l| matches!(*l, "c" | "cpp" | "rust"))
                        .or_else(|| crate::index::language(std::path::Path::new(&doc_path)))
                        .unwrap_or("c");
                    let mut doc = Doc::new(
                        &doc_path,
                        lang,
                        text.trim_start_matches('\u{feff}').to_owned(),
                        revision.unwrap_or(0),
                    );
                    doc.parse();
                    local = Some(doc);
                }
            } else if !full {
                self.ask(
                    "winc/getEditor",
                    json!({"text":true}),
                    Waiting::Bookmark { action, full: true },
                );
                return;
            }
        }
        let doc = known.or(local.as_ref());
        if path.is_none() {
            path = doc.map(|d| d.path.clone());
        }
        let Some(path) = path.filter(|p| !p.is_empty()) else {
            self.bookmark_failed(action);
            return;
        };
        let name = doc
            .and_then(|d| {
                d.word_offset(line, column)
                    .map(|(word, _)| word.to_owned())
                    .or_else(|| d.enclosing(line, column).map(|f| f.place.name.clone()))
            })
            .filter(|name| {
                !name.is_empty()
                    && name.chars().count() <= 1024
                    && !name.contains(['\n', '\r', '\0'])
            })
            .unwrap_or_else(|| format!("L{line}"));
        let place = Place {
            path,
            name,
            line,
            column,
        };
        let anchor = doc.map_or_else(String::new, |d| clean_anchor(d.line(line)));
        let old_target = self.bookmark_target.clone();
        let existing = self
            .project
            .bookmarks
            .iter()
            .position(|b| b.place.same(&place));
        self.bookmark_target = Some(place.clone());
        match action {
            BookmarkAction::Refresh => {
                self.bookmark_draft = existing
                    .map(|i| self.project.bookmarks[i].note.clone())
                    .unwrap_or_default();
                self.bookmark_edit = None;
                self.render();
            }
            BookmarkAction::Save => {
                if !self.index.includes(&place.path) {
                    self.bookmark_failed(action);
                    return;
                }
                let note = Self::clean_note(&self.bookmark_draft);
                self.save_bookmark_note(place.clone(), note.clone(), anchor.clone());
                if existing.is_some() || self.project.bookmarks.iter().any(|b| b.place.same(&place))
                {
                    self.bookmark_draft = note;
                    self.bookmark_edit = None;
                }
                self.render();
            }
            BookmarkAction::Toggle => {
                if !self.index.includes(&place.path) {
                    self.bookmark_failed(action);
                    return;
                }
                if let Some(i) = existing {
                    self.project.bookmarks.remove(i);
                    if let Some(edit) = self.bookmark_edit {
                        if edit == i {
                            self.bookmark_edit = None;
                        } else if edit > i {
                            self.bookmark_edit = Some(edit - 1);
                        }
                    }
                    self.bookmark_draft.clear();
                    self.changed_project();
                } else {
                    let note = if self.task == Task::Bookmarks
                        && old_target.as_ref().is_some_and(|t| t.same(&place))
                    {
                        Self::clean_note(&self.bookmark_draft)
                    } else {
                        String::new()
                    };
                    let before = self.project.bookmarks.len();
                    self.save_bookmark_note(place.clone(), note.clone(), anchor.clone());
                    if self.project.bookmarks.len() > before {
                        self.bookmark_draft = note;
                    }
                }
                self.render();
            }
        }
    }
    pub(super) fn save_bookmark_edit(&mut self) {
        let Some(i) = self.bookmark_edit else {
            return;
        };
        let Some(bookmark) = self.project.bookmarks.get_mut(i) else {
            self.bookmark_edit = None;
            self.render();
            return;
        };
        let sync = self
            .bookmark_target
            .as_ref()
            .is_some_and(|t| t.same(&bookmark.place))
            && self.bookmark_draft == bookmark.note;
        bookmark.note = Self::clean_note(&self.bookmark_edit_draft);
        if sync {
            self.bookmark_draft.clone_from(&bookmark.note);
        }
        self.bookmark_edit_draft = bookmark.note.clone();
        self.bookmark_edit = None;
        self.changed_project();
        self.render();
    }
    pub(super) fn bookmark_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
            "bookmark-refresh" => {
                self.request_bookmark(BookmarkAction::Refresh);
                true
            }
            "bookmark-save" => {
                self.request_bookmark(BookmarkAction::Save);
                true
            }
            "bookmark" | "bookmark-toggle" => {
                self.switch_task(Task::Bookmarks);
                self.request_bookmark(BookmarkAction::Toggle);
                self.render();
                true
            }
            "bookmark-remove" => {
                if let Some(target) = self.bookmark_target.clone()
                    && let Some(i) = self
                        .project
                        .bookmarks
                        .iter()
                        .position(|b| b.place.same(&target))
                {
                    self.project.bookmarks.remove(i);
                    if let Some(edit) = self.bookmark_edit {
                        if edit == i {
                            self.bookmark_edit = None;
                        } else if edit > i {
                            self.bookmark_edit = Some(edit - 1);
                        }
                    }
                    self.bookmark_draft.clear();
                    self.changed_project();
                }
                self.render();
                true
            }
            "clear-bookmarks" | "clear-tags" => {
                self.project.bookmarks.clear();
                self.bookmark_edit = None;
                self.bookmark_edit_draft.clear();
                self.bookmark_draft.clear();
                self.changed_project();
                self.render();
                true
            }
            "bookmark-edit-save" => {
                self.save_bookmark_edit();
                true
            }
            "bookmark-edit-cancel" => {
                self.bookmark_edit = None;
                self.bookmark_edit_draft.clear();
                self.render();
                true
            }
            "bookmark-export" => {
                self.export_bookmarks();
                self.render();
                true
            }
            "bookmark-import" => {
                self.ask(
                    "winc/chooseFile",
                    json!({
                        "title": self.lang.text("Import bookmarks", "导入书签"),
                        "extensions": ["json"],
                        "multiple": false
                    }),
                    Waiting::BookmarkImportChoose,
                );
                true
            }
            "bookmarks" => {
                if let Some(i) = p["item"].as_str().and_then(|v| v.parse::<usize>().ok())
                    && let Some(saved) = self.project.bookmarks.get(i).cloned()
                {
                    self.open_hit(Hit::local(saved.place));
                }
                true
            }
            _ => {
                if let Some(i) = id
                    .strip_prefix("bookmark-open-")
                    .or_else(|| id.strip_prefix("tag-open-"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(saved) = self.project.bookmarks.get(i).cloned() {
                        self.open_hit(Hit::local(saved.place));
                    }
                    return true;
                }
                if let Some(i) = id
                    .strip_prefix("bookmark-edit-")
                    .or_else(|| id.strip_prefix("tag-edit-"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(saved) = self.project.bookmarks.get(i) {
                        self.bookmark_edit = Some(i);
                        self.bookmark_edit_draft = saved.note.clone();
                        self.switch_task(Task::Bookmarks);
                        self.render();
                    }
                    return true;
                }
                if let Some(i) = id
                    .strip_prefix("bookmark-delete-")
                    .or_else(|| id.strip_prefix("tag-delete-"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if i < self.project.bookmarks.len() {
                        let removed = self.project.bookmarks.remove(i);
                        if self
                            .bookmark_target
                            .as_ref()
                            .is_some_and(|t| t.same(&removed.place))
                            && self.bookmark_draft == removed.note
                        {
                            self.bookmark_draft.clear();
                        }
                        if let Some(edit) = self.bookmark_edit {
                            if edit == i {
                                self.bookmark_edit = None;
                                self.bookmark_edit_draft.clear();
                            } else if edit > i {
                                self.bookmark_edit = Some(edit - 1);
                            }
                        }
                        self.changed_project();
                        self.render();
                    }
                    return true;
                }
                false
            }
        }
    }
}
