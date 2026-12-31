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
            || state.options.exclude.len() > 2048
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
            })
            .collect();
        for tag in state.tags {
            if let Some(bookmark) = bookmarks.iter_mut().find(|b| b.place.same(&tag.place)) {
                bookmark.note = tag.text;
            } else if bookmarks.len() < MAX_BOOKMARKS {
                bookmarks.push(Bookmark {
                    place: tag.place,
                    note: tag.text,
                });
            }
        }
        for bookmark in &pending {
            if let Some(existing) = bookmarks.iter_mut().find(|b| b.place.same(&bookmark.place)) {
                if !bookmark.note.is_empty() {
                    existing.note.clone_from(&bookmark.note);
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
    fn save_bookmark_note(&mut self, place: Place, note: String) {
        if let Some(bookmark) = self
            .project
            .bookmarks
            .iter_mut()
            .find(|b| b.place.same(&place))
        {
            bookmark.note = note;
        } else if self.project.bookmarks.len() < MAX_BOOKMARKS {
            self.project.bookmarks.push(Bookmark { place, note });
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
                self.save_bookmark_note(place.clone(), note.clone());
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
                    let note = if self.show_bookmarks
                        && old_target.as_ref().is_some_and(|t| t.same(&place))
                    {
                        Self::clean_note(&self.bookmark_draft)
                    } else {
                        String::new()
                    };
                    let before = self.project.bookmarks.len();
                    self.save_bookmark_note(place.clone(), note.clone());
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
        bookmark.note = Self::clean_note(&self.bookmark_edit_draft);
        self.bookmark_edit_draft = bookmark.note.clone();
        self.bookmark_edit = None;
        self.changed_project();
        self.render();
    }
    pub(super) fn bookmark_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
            "tags" => {
                self.show_bookmarks = !self.show_bookmarks;
                if self.show_bookmarks {
                    self.request_bookmark(BookmarkAction::Refresh);
                } else {
                    self.bookmark_edit = None;
                }
                self.render();
                true
            }
            "bookmark-refresh" => {
                self.request_bookmark(BookmarkAction::Refresh);
                true
            }
            "bookmark-save" => {
                self.request_bookmark(BookmarkAction::Save);
                true
            }
            "bookmark" | "bookmark-toggle" => {
                self.show_bookmarks = true;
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
                        self.show_bookmarks = true;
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
                        self.project.bookmarks.remove(i);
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
