//! On-disk symbol table for one local Winc workspace. Only the worker reads
//! files. Editor snapshots shadow entire files, including deleted functions.
pub(crate) mod browse;
pub(crate) mod c_library;
mod cache;
pub(crate) mod callbacks;
mod calls;
pub(crate) use calls::EditorCallers;
mod catalog;
pub use cache::CacheFailure;
pub mod conditions;
pub mod references;
use crate::model::Via;
use crate::source::*;
use catalog::{Catalog, FunctionView};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant};

pub const EXTENSIONS: &[&str] = &[
    "c", "h", "cpp", "cc", "cxx", "hpp", "hh", "hxx", "ipp", "inl", "rs", "tpp", "ixx", "cppm",
    "c++", "h++",
];
pub fn language(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    match ext.to_ascii_lowercase().as_str() {
        "rs" => Some("rust"),
        "c" if ext != "C" => Some("c"),
        "h" => Some("c"),
        s if EXTENSIONS.contains(&s) => Some("cpp"),
        _ => None,
    }
}
fn ignored(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    matches!(
        name.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".metadata"
            | ".cache"
            | ".idea"
            | ".vs"
            | "node_modules"
            | "target"
            | "build"
            | "cmakefiles"
            | "__pycache__"
    ) || name.starts_with("cmake-build-")
        || name.starts_with("_backup_")
}
pub(crate) fn key(path: &str) -> String {
    path.strip_prefix(r"\\?\")
        .unwrap_or(path)
        .replace('/', "\\")
        .to_lowercase()
}

pub fn local_root(p: &Value) -> Option<PathBuf> {
    if !p["remote"].is_null() {
        return None;
    }
    let raw = p["path"].as_str().or_else(|| p.as_str())?;
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let path = PathBuf::from(raw);
    (path.is_absolute()
        && path.parent().is_some()
        && !raw.starts_with(['\\', '/'])
        && !path.components().any(|c| c == Component::ParentDir))
    .then_some(path)
}

fn in_scope(root: &Path, file: &Path) -> bool {
    if language(file).is_none() {
        return false;
    }
    let (Some(root), Some(file)) = (root.to_str(), file.to_str()) else {
        return false;
    };
    let (root, file) = (key(root), key(file));
    let Some(relative) = Path::new(&file).strip_prefix(&root).ok() else {
        return false;
    };
    relative
        .components()
        .all(|c| matches!(c, Component::Normal(s) if !ignored(s)))
}
fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes directory junctions as well as symbolic links.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn read_source(path: &Path, real_root: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    read_text(path, real_root, &meta)
}
fn read_text_reason(
    path: &Path,
    real_root: &Path,
    meta: &fs::Metadata,
) -> Result<String, &'static str> {
    if linked(meta) {
        return Err("linked-file");
    }
    if !meta.is_file() {
        return Err("not-a-file");
    }
    if meta.len() > MAX_TEXT as u64 {
        return Err("file-too-large");
    }
    let real = path.canonicalize().map_err(|_| "unreadable")?;
    if !real.starts_with(real_root) {
        return Err("outside-workspace");
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    fs::File::open(real)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "permission-denied"
            } else {
                "unreadable"
            }
        })?
        .take(MAX_TEXT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "unreadable")?;
    source_text(bytes, is_header(path.to_str().ok_or("unreadable")?))
        .ok_or("unsupported-encoding-or-size")
}
fn read_text(path: &Path, real_root: &Path, meta: &fs::Metadata) -> Option<String> {
    read_text_reason(path, real_root, meta).ok()
}
fn parse_file_reason(
    path: &Path,
    real_root: &Path,
    meta: &fs::Metadata,
) -> Result<Doc, &'static str> {
    let text = read_text_reason(path, real_root, meta)?;
    let mut doc = Doc::new(
        path.to_str().ok_or("unreadable")?,
        language(path).ok_or("unreadable")?,
        text,
        0,
    );
    doc.parse_index();
    (!doc.dirty).then_some(doc).ok_or("parse-failed")
}
fn parse_file(path: &Path, real_root: &Path, meta: &fs::Metadata) -> Option<Doc> {
    parse_file_reason(path, real_root, meta).ok()
}

struct CatalogFiles<'a> {
    catalog: &'a Catalog,
    cache: std::cell::RefCell<HashMap<String, Arc<str>>>,
}
impl crate::preproc::MacroEnv for CatalogFiles<'_> {
    fn macro_defs(&self, name: &str, origin: &str) -> Vec<Place> {
        if language(Path::new(origin)) == Some("rust") {
            return Vec::new();
        }
        let visible = |p: &Place| same_path(origin, &p.path) || is_header(&p.path);
        self.catalog
            .macro_defs(name)
            .filter(|p| visible(p))
            .collect()
    }
    fn read_source(&self, path: &str) -> Option<Arc<str>> {
        if let Some(text) = self.cache.borrow().get(path) {
            return Some(text.clone());
        }
        if linked(&fs::symlink_metadata(path).ok()?) {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_TEXT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let text: Arc<str> = source_text(bytes, is_header(path))?.into();
        self.cache
            .borrow_mut()
            .insert(path.to_owned(), text.clone());
        Some(text)
    }
}

fn expand_catalog_macros(catalog: &mut Catalog, real: &Path) -> Option<()> {
    let groups = catalog.macro_call_files();
    if groups.is_empty() {
        return Some(());
    }
    let replacements = {
        let env = CatalogFiles {
            catalog,
            cache: std::cell::RefCell::new(HashMap::new()),
        };
        let mut replacements = Vec::new();
        for (path, calls) in groups {
            let file = Path::new(&path);
            let meta = fs::symlink_metadata(file).ok()?;
            let Some(doc) = parse_file(file, real, &meta) else {
                continue;
            };
            for (function, call) in calls {
                let Some(expanded) = crate::preproc::expand_call(&env, &doc, &call) else {
                    continue;
                };
                let expansion = expanded.text;
                let mut targets = crate::preproc::called_names(&expansion);
                targets.retain(|name| name != &call.name && env.catalog.has_definition(name));
                if !targets.is_empty() {
                    replacements.push((function, call, targets));
                }
            }
        }
        replacements
    };
    catalog.apply_macro_expansions(replacements)
}

// A build is a transaction. The UI owns the last usable catalog until a
// completed replacement is accepted. Only the explicit build action calls walk.
#[derive(Default)]
struct Progress {
    discovered: AtomicUsize,
    total: AtomicUsize,
    parsed: AtomicUsize,
}
enum Build {
    Unchanged,
    Updated(Arc<Catalog>, cache::Pending, usize),
}
struct Scan {
    rx: Receiver<Option<Build>>,
    cancelled: Arc<AtomicBool>,
    progress: Arc<Progress>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

// Restrict scans to explicitly selected top-level directories. Never follow
// junctions or let an absolute component replace the workspace root.
fn valid_folder(name: &str) -> bool {
    !name.is_empty()
        && !name.contains([
            '/', '\\', ':', '\0', '\r', '\n', '*', '?', '"', '<', '>', '|',
        ])
        && !name.ends_with(['.', ' '])
        && !ignored(name.as_ref())
        && name.encode_utf16().count() <= 255
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

pub(super) fn valid_scope(names: &[String]) -> bool {
    let mut seen = HashSet::new();
    names
        .iter()
        .all(|s| valid_folder(s) && seen.insert(s.to_ascii_lowercase()))
}

pub struct Folders {
    pub options: Vec<String>,
    pub chosen: Vec<bool>,
    pub all: bool,
    pub page: usize,
    pub generation: u64,
}

impl Folders {
    pub const PAGE_SIZE: usize = 12;
    pub fn count(&self) -> usize {
        self.chosen.iter().filter(|&&v| v).count()
    }
    pub fn change(&mut self, key: &str, value: Option<bool>) -> bool {
        let Some((stamp, key)) = key.split_once('-') else {
            return false;
        };
        if stamp.parse::<u64>().ok() != Some(self.generation) {
            return false;
        }
        if key == "all" {
            self.all = value.unwrap_or(!self.all);
            self.chosen.fill(self.all);
        } else if let Some(slot) = key
            .parse::<usize>()
            .ok()
            .and_then(|i| self.chosen.get_mut(i))
        {
            *slot = value.unwrap_or(!*slot);
            self.all = false;
        } else {
            return false;
        }
        true
    }
    pub fn selection(&self) -> Option<Vec<String>> {
        if self.all {
            return Some(Vec::new());
        }
        let selected: Vec<_> = self
            .options
            .iter()
            .zip(&self.chosen)
            .filter(|(_, yes)| **yes)
            .map(|(name, _)| name.clone())
            .collect();
        (!selected.is_empty()).then_some(selected)
    }
}

fn stamp(m: &fs::Metadata) -> Option<(u64, u64)> {
    let ns = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((m.len(), ns.try_into().ok()?))
}
struct Input {
    stamp: Option<(u64, u64)>,
    path: PathBuf,
    size: u64,
}

fn walk(
    root: &Path,
    scope: &[String],
    stop: &AtomicBool,
    progress: &Progress,
) -> Option<(Vec<Input>, usize)> {
    if !valid_scope(scope) {
        return None;
    }
    let mut dirs = vec![];
    if scope.is_empty() {
        dirs.push(root.to_owned());
    }
    for name in scope {
        let path = root.join(name);
        let meta = fs::symlink_metadata(&path).ok()?;
        if linked(&meta) || !meta.is_dir() {
            return None;
        }
        dirs.push(path);
    }
    let mut files = vec![];
    let mut skipped = 0;
    while let Some(dir) = dirs.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            if dir == root || dir.parent() == Some(root) && !scope.is_empty() {
                return None;
            }
            skipped += 1;
            continue;
        };
        for entry in entries {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                skipped += 1;
                continue;
            };
            if linked(&meta) {
                continue;
            }
            if meta.is_dir() {
                if !ignored(&entry.file_name()) {
                    dirs.push(entry.path());
                }
            } else if meta.is_file() && language(&entry.path()).is_some() {
                files.push(Input {
                    path: entry.path(),
                    size: meta.len(),
                    stamp: stamp(&meta),
                });
                progress.discovered.store(files.len(), Ordering::Relaxed);
            }
        }
    }
    Some((files, skipped))
}

// Hint only. Trim unused heap pages after batches of short-lived syntax
// trees, without evicting the live index or touching the working set.
#[cfg(windows)]
fn release_scratch() {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeap, HeapOptimizeResources, HeapSetInformation},
        SystemServices::{
            HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
        },
    };
    let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: the process owns this heap, info is live during the call and
    // the size matches the requested information class. Failure is harmless.
    unsafe {
        HeapSetInformation(
            GetProcessHeap(),
            HeapOptimizeResources,
            std::ptr::from_ref(&info).cast(),
            size_of_val(&info),
        );
    }
}
fn build(
    root: &Path,
    previous: Option<&Catalog>,
    saves: &[PathBuf],
    scope: Vec<String>,
    stop: &AtomicBool,
    progress: &Progress,
) -> Option<Build> {
    let real = root.canonicalize().ok()?;
    let (mut files, skipped) = if !saves.is_empty() {
        let old = previous?;
        let mut inputs: Vec<Input> = old
            .files
            .iter()
            .map(|f| Input {
                path: PathBuf::from(old.file_path(f)),
                size: 0,
                stamp: f.stamp,
            })
            .collect();
        for path in saves {
            inputs.retain(|f| !same_path(&f.path.to_string_lossy(), &path.to_string_lossy()));
            inputs.push(Input {
                path: path.clone(),
                size: fs::metadata(path).ok()?.len(),
                stamp: None,
            });
        }
        (inputs, old.skipped)
    } else {
        walk(root, &scope, stop, progress)?
    };
    let count = files.len();
    progress.total.store(count, Ordering::Relaxed);
    // A matching file set needs neither a second symbol table nor a disk write.
    // Explicit rebuilds, save notifications and old snapshots bypass this path.
    if let Some(old) = previous
        && saves.is_empty()
        && !old.missing_extras
        && old.scope == scope
        && skipped == old.skipped
        && count == old.files.len()
        && files.iter().all(|input| {
            !stop.load(Ordering::Relaxed)
                && input
                    .path
                    .to_str()
                    .zip(input.stamp)
                    .and_then(|(p, s)| old.matching_file(p, s))
                    .is_some()
        })
        && (cache::location(root).is_ok_and(|p| p.is_file())
            || cache::legacy_location(root).is_ok_and(|p| p.is_file()))
    {
        progress.parsed.store(count, Ordering::Relaxed);
        return Some(Build::Unchanged);
    }
    let mut header_changed = saves.iter().any(|p| is_header(&p.to_string_lossy()));
    if !header_changed && let Some(old) = previous {
        header_changed = files.iter().any(|f| {
            let Some(path) = f.path.to_str() else {
                return false;
            };
            is_header(path)
                && f.stamp
                    .is_some_and(|s| old.matching_file(path, s).is_none())
        });
    }
    let mut catalog = Catalog::new(scope, skipped);
    if let Some(old) = previous {
        files.retain(|f| {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            let reused = f
                .stamp
                .zip(f.path.to_str())
                .and_then(|(s, p)| {
                    if old.missing_roles || header_changed && !is_header(p) {
                        return None;
                    }
                    old.reuse(p, s, &mut catalog)
                })
                .is_some();
            if reused {
                progress.parsed.fetch_add(1, Ordering::Relaxed);
            }
            !reused
        });
        if stop.load(Ordering::Relaxed) {
            return None;
        }
    }
    let reused = count - files.len();
    // Large generated headers and initializers can produce very large syntax
    // trees. Let one worker tackle them while others handle the smaller jobs.
    // Start with the largest before the replacement catalog has grown.
    files.sort_unstable_by_key(|f| std::cmp::Reverse(f.size));
    const LARGE_FILE: u64 = 640 * 1024;
    let (large, small) = files.split_at(files.partition_point(|f| f.size >= LARGE_FILE));
    let parse = |input: &Input| -> Result<_, &'static str> {
        let path = &input.path;
        let meta = fs::symlink_metadata(path).map_err(|_| "unreadable")?;
        let doc = parse_file_reason(path, &real, &meta)?;
        let signature = stamp(&meta).ok_or("metadata-unavailable")?;
        if Some(signature) != stamp(&fs::symlink_metadata(path).map_err(|_| "unreadable")?) {
            return Err("changed-during-scan");
        }
        Ok((
            signature,
            doc.path,
            doc.functions,
            doc.macros,
            doc.declarations,
            doc.symbols,
            doc.qualified_calls,
        ))
    };
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .saturating_sub(1)
        .clamp(1, 6)
        .min(files.len().div_ceil(8).max(1));
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::sync_channel(workers * 2);
    std::thread::scope(|pool| {
        for worker in 0..workers {
            let tx = tx.clone();
            let next = &next;
            let reserved = if worker == 0 { large } else { &[] };
            std::thread::Builder::new()
                .spawn_scoped(pool, move || {
                    let shared = std::iter::from_fn(|| {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        small.get(small.len().checked_sub(i + 1)?)
                    });
                    for path in reserved.iter().chain(shared) {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if tx.send(parse(path)).is_err() {
                            break;
                        }
                    }
                })
                .ok()?;
        }
        drop(tx);
        for result in rx {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            if let Ok((signature, path, functions, macros, declarations, extras, qualified)) =
                result
            {
                catalog.insert(path, functions, macros, declarations, extras)?;
                let file = catalog.files.last_mut()?;
                file.stamp = Some(signature);
                file.qualified_calls = qualified.into_boxed_slice();
            } else if !saves.is_empty() {
                return None;
            } else {
                catalog.skipped += 1;
                if let Err(reason) = result {
                    *catalog
                        .skipped_reasons
                        .entry(reason.to_owned())
                        .or_default() += 1;
                }
            }
            progress.parsed.fetch_add(1, Ordering::Relaxed);
        }
        (progress.parsed.load(Ordering::Relaxed) == count && !stop.load(Ordering::Relaxed))
            .then_some(())
    })?;
    catalog.prepare_macro_calls();
    expand_catalog_macros(&mut catalog, &real)?;
    catalog.finish();
    let pending = cache::prepare(root, &catalog, stop).ok()?;
    Some(Build::Updated(Arc::new(catalog), pending, reused))
}

#[derive(Default)]
pub struct Index {
    pub lang: crate::locale::Lang,
    pub root: Option<PathBuf>,
    pub failed: bool,
    pub issue: Option<CacheFailure>,
    pub denied: bool,
    pub waiting: bool,
    pub due: Option<Instant>,
    table: Arc<Catalog>,
    reused: usize,
    scan: Option<Scan>,
    pub complete: bool,
    pub authorized: bool,
    pub on_save: bool,
    saves: Vec<PathBuf>,
    pub save_due: Option<Instant>,
    pub scope: Vec<String>,
    notice: Option<&'static str>,
}

impl Index {
    /// The 0.4.0 single-instance opener doesn't do the plugin API's scope
    /// checks. Recheck the file at click time, including for LSP and history.
    pub fn jump_path(&self, raw: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        let file = Path::new(raw);
        if !self.authorized
            || self.waiting
            || self.denied
            || !file.is_absolute()
            || raw.starts_with(['\\', '/'])
            || raw.get(2..)?.contains([':', '\0', '\r', '\n'])
            || !in_scope(root, file)
        {
            return None;
        }
        let real_root = root.canonicalize().ok()?;
        let real_file = file.canonicalize().ok()?;
        let meta = file.symlink_metadata().ok()?;
        (real_file.starts_with(&real_root)
            && in_scope(&real_root, &real_file)
            && !linked(&meta)
            && meta.is_file()
            && meta.len() <= MAX_TEXT as u64)
            .then(|| file.to_path_buf())
    }

    pub fn settings_path(&self) -> Option<PathBuf> {
        cache::settings_location(self.root.as_ref()?).ok()
    }
    pub fn includes(&self, path: &str) -> bool {
        self.root
            .as_ref()
            .is_none_or(|r| in_scope(r, Path::new(path)))
    }
    pub fn set_root(&mut self, root: Option<PathBuf>) {
        #[cfg(windows)]
        let release = self.complete;
        *self = Self {
            root,
            ..Self::default()
        };
        #[cfg(windows)]
        if release {
            release_scratch();
        }
    }
    // Enumerate one authorized level only, on explicit user request.
    pub fn folders(&self, generation: u64) -> Option<Folders> {
        let root = self
            .root
            .as_ref()
            .filter(|_| self.authorized && !self.denied && !self.waiting && !self.busy())?;
        let mut options = Vec::new();
        for entry in fs::read_dir(root).ok()?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir()
                && !linked(&meta)
                && let Ok(name) = entry.file_name().into_string()
                && valid_folder(&name)
            {
                options.push(name);
            }
        }
        options.sort_by_cached_key(|s| s.to_lowercase());
        let all = self.scope.is_empty();
        let saved: HashSet<_> = self.scope.iter().map(|s| s.to_ascii_lowercase()).collect();
        let chosen = options
            .iter()
            .map(|s| all || saved.contains(&s.to_ascii_lowercase()))
            .collect();
        Some(Folders {
            options,
            chosen,
            all,
            page: 0,
            generation,
        })
    }
    pub fn progress(&self) -> Option<(usize, usize)> {
        let p = &self.scan.as_ref()?.progress;
        let done = p.parsed.load(Ordering::Relaxed);
        let total = p.total.load(Ordering::Relaxed);
        Some((done.min(total), total))
    }
    pub fn busy(&self) -> bool {
        self.scan.is_some()
    }
    /// Never enumerate the project, validate timestamps or rebuild on a cache miss.
    pub fn restore(&mut self) {
        let Some(root) = self.root.as_ref().filter(|_| self.authorized) else {
            return;
        };
        match cache::load(root) {
            Ok(Some(catalog)) => {
                self.scope.clone_from(&catalog.scope);
                self.table = Arc::new(catalog);
                self.complete = true;
                self.notice = Some(self.lang.text("Index loaded", "已读取本地索引"));
            }
            Ok(None) => {
                self.issue = None;
            }
            Err(issue) => {
                self.failed = true;
                self.complete = false;
                self.issue = Some(issue);
                self.notice = Some(self.lang.text(
                    "Cannot read the index. Rebuild it manually.",
                    "索引无法读取，请手动重建",
                ));
            }
        }
    }
    pub fn issue_detail(&self) -> Option<String> {
        let issue = self.issue?;
        let lang = self.lang;
        let (en, zh) = match issue {
            CacheFailure::Corrupt => (
                "The saved index is invalid or truncated. Rebuild to replace it; CodeScope keeps the old file until you confirm.",
                "已保存的索引内容损坏或已截断。点击重建可重新生成，确认前不会覆盖原文件。",
            ),
            CacheFailure::UnsupportedFormat => (
                "The saved index uses a format from another CodeScope version. Rebuild to migrate it.",
                "已保存的索引来自其他 CodeScope 版本。点击重建可迁移为当前格式。",
            ),
            CacheFailure::WrongWorkspace => (
                "The saved index belongs to a different workspace. Rebuild for the current folder.",
                "已保存的索引属于其他工作区。请为当前文件夹重新构建。",
            ),
            CacheFailure::TooLarge => (
                "The saved index exceeds the safe size limit. Rebuild to create a smaller snapshot.",
                "已保存的索引超过安全大小限制。请重建以生成更小的索引文件。",
            ),
            CacheFailure::Permission => (
                "CodeScope cannot read the saved index. Check folder permissions, then rebuild.",
                "CodeScope 没有权限读取已保存的索引。请检查目录权限后重建。",
            ),
            CacheFailure::Io => (
                "The saved index could not be read. Check the workspace folder, then rebuild.",
                "读取已保存的索引时发生 I/O 错误。请检查工作区目录后重建。",
            ),
        };
        Some(lang.text(en, zh).into())
    }
    pub fn skipped_reason(&self, key: &str) -> String {
        let lang = self.lang;
        let (en, zh) = match key {
            "linked-file" => ("linked files", "符号链接文件"),
            "not-a-file" => ("non-regular files", "非普通文件"),
            "file-too-large" => ("files over 2 MiB", "超过 2 MiB 的文件"),
            "outside-workspace" => ("paths outside the workspace", "工作区外的路径"),
            "permission-denied" => ("permission denied", "没有权限"),
            "unreadable" => ("unreadable files", "无法读取"),
            "unsupported-encoding-or-size" => ("unsupported encoding", "不支持的编码"),
            "changed-during-scan" => ("changed during scan", "扫描期间发生变化"),
            "metadata-unavailable" => ("missing metadata", "无法读取文件元数据"),
            "parse-failed" => ("parse failures", "解析失败"),
            _ => ("other", "其他原因"),
        };
        lang.text(en, zh).into()
    }
    pub fn skipped_reasons(&self) -> Vec<(String, usize)> {
        let mut reasons: Vec<_> = self
            .table
            .skipped_reasons
            .iter()
            .map(|(key, count)| (self.skipped_reason(key), *count))
            .collect();
        reasons.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        reasons
    }
    pub fn saved(&mut self, path: &str) {
        if !self.on_save
            || !self.authorized
            || !self.complete
            || self.scope_changed()
            || !self.includes(path)
        {
            return;
        }
        let Some(root) = self.root.as_ref() else {
            return;
        };
        let p = Path::new(path);
        if !self.scope.is_empty() && !self.scope.iter().any(|s| p.starts_with(root.join(s))) {
            return;
        }
        if !self.saves.iter().any(|v| v == p) {
            self.saves.push(p.to_owned());
        }
        self.save_due = Some(Instant::now() + Duration::from_millis(480));
    }
    pub fn flush_saves(&mut self) {
        self.save_due = None;
        if self.on_save && !self.scope_changed() && !self.saves.is_empty() {
            if self.busy() {
                self.save_due = Some(Instant::now() + Duration::from_millis(500));
                return;
            }
            let paths = std::mem::take(&mut self.saves);
            self.scan_files(true, paths);
        } else {
            self.saves.clear();
        }
    }
    pub fn start(&mut self) {
        self.scan_files(false, vec![]);
    }
    pub fn incremental(&mut self) {
        self.scan_files(true, vec![]);
    }
    fn scan_files(&mut self, reuse: bool, saves: Vec<PathBuf>) {
        let Some(root) = self
            .root
            .clone()
            .filter(|_| self.authorized && !self.busy())
        else {
            return;
        };
        self.failed = false;
        self.issue = None;
        self.notice = None;
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Progress::default());
        self.scan = Some(Scan {
            rx,
            cancelled: cancelled.clone(),
            progress: progress.clone(),
        });
        self.due = Some(Instant::now() + Duration::from_millis(120));
        let scope = self.scope.clone();
        let old = (reuse && self.complete).then(|| self.table.clone());
        std::thread::spawn(move || {
            let result = build(&root, old.as_deref(), &saves, scope, &cancelled, &progress);
            #[cfg(windows)]
            release_scratch();
            let _ = tx.send(result);
        });
    }
    pub fn stop(&mut self) {
        self.saves.clear();
        self.save_due = None;
        if self.scan.take().is_some() {
            self.due = None;
            self.notice = Some(if self.complete {
                self.lang
                    .text("Stopped. Previous index kept", "已停止，保留原索引")
            } else {
                self.lang
                    .text("Stopped. No index built", "已停止，未建立索引")
            });
        }
    }
    pub fn poll(&mut self) -> bool {
        self.due = None;
        let Some(scan) = &self.scan else { return false };
        let result = match scan.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                self.due = Some(Instant::now() + Duration::from_millis(140));
                return false;
            }
            Ok(result) => result,
            Err(_) => None,
        };
        self.scan = None;
        if let Some(Build::Unchanged) = result {
            self.reused = self.table.files.len();
            self.issue = None;
            self.notice = Some(self.lang.text("Index ready", "工程索引完成"));
            // Only redraw status. No symbol, graph or condition data changed.
            return false;
        }
        if let Some(Build::Updated(catalog, pending, reused)) = result
            && pending.commit().is_ok()
        {
            self.table = catalog;
            self.reused = reused;
            self.complete = true;
            self.issue = None;
            self.notice = Some(self.lang.text("Index ready", "工程索引完成"));
            return true;
        }
        self.failed = true;
        self.notice = Some(if self.complete {
            self.lang.text(
                "Rebuild or save failed. Previous index kept",
                "重建或保存失败，保留原索引",
            )
        } else {
            self.lang.text(
                "Index failed. Check folders and local write access.",
                "索引失败，请检查选定目录和本地写入权限",
            )
        });
        false
    }
    pub fn status(&self) -> String {
        let lang = self.lang;
        if self.waiting {
            return lang
                .text("Checking workspace access…", "正在确认工作区权限…")
                .into();
        }
        if self.denied {
            return lang
                .text(
                    "Access denied · Current file only",
                    "工作区访问被拒绝 · 仅当前文件",
                )
                .into();
        }
        if self.root.is_none() {
            return lang
                .text("Open a local workspace folder", "请打开本地工程文件夹")
                .into();
        }
        if !self.authorized {
            return lang
                .text(
                    "Workspace changed · Load index on demand",
                    "已切换工程，按需读取索引",
                )
                .into();
        }
        if let Some((done, total)) = self.progress() {
            return if total == 0 {
                let found = self
                    .scan
                    .as_ref()
                    .map_or(0, |s| s.progress.discovered.load(Ordering::Relaxed));
                localized!(
                    lang,
                    "Listing files… · {found} found",
                    "正在列出工程文件… · 已找到 {found} 个"
                )
            } else if total == done {
                localized!(
                    lang,
                    "Saving index · {done}/{total} files",
                    "正在保存索引 · {done}/{total} 文件"
                )
            } else {
                localized!(
                    lang,
                    "Indexing · {done}/{total} files",
                    "正在建立索引 · {done}/{total} 文件"
                )
            };
        }
        if !self.complete {
            return self
                .notice
                .unwrap_or(lang.text("No workspace index", "尚未建立工程索引"))
                .into();
        }
        let label = self
            .notice
            .unwrap_or(self.lang.text("Index ready", "工程索引完成"));
        let skipped = self.table.skipped;
        let extra = if skipped == 0 {
            String::new()
        } else {
            localized!(lang, " · {skipped} skipped", " · 跳过 {skipped}")
        };
        let reused = self.reused;
        let extra = if reused > 0 {
            localized!(lang, "{extra} · {reused} reused", "{extra} · 复用 {reused}")
        } else {
            extra
        };
        let macros = self.table.macro_count;
        let summary = if macros == 0 {
            String::new()
        } else if macros == 1 {
            lang.text(" · 1 macro name", " · 1 个宏名").into()
        } else {
            localized!(lang, " · {macros} macro names", " · {macros} 个宏名")
        };
        localized!(
            lang,
            "{label} · {} files · {} functions{summary}{extra}",
            "{label} · {} 文件 · {} 函数{summary}{extra}",
            self.table.files.len(),
            self.table.functions.len()
        )
    }
    pub fn skipped(&self) -> usize {
        self.table.skipped
    }
    pub fn search<'a>(&'a self, docs: &'a Docs) -> Search<'a> {
        Search::new(&self.table, docs)
    }
    #[cfg(test)]
    pub(crate) fn set_test_table(&mut self, docs: Vec<Doc>) {
        let mut catalog = Catalog::new(Vec::new(), 0);
        for mut doc in docs {
            doc.parse_index();
            let _ = catalog.insert(
                doc.path,
                doc.functions,
                doc.macros,
                doc.declarations,
                doc.symbols,
            );
        }
        catalog.finish();
        self.table = Arc::new(catalog);
        self.complete = true;
    }
    pub fn scope_changed(&self) -> bool {
        self.complete && self.scope != self.table.scope
    }
    pub fn old_index(&self) -> bool {
        self.table.legacy
    }
    pub fn missing_symbols(&self) -> bool {
        self.table.missing_extras
    }
    pub fn missing_declarations(&self) -> bool {
        self.table.missing_declarations
    }
    pub fn missing_roles(&self) -> bool {
        self.table.missing_roles
    }
    pub fn file_counts(&self) -> (usize, usize) {
        (self.table.files.len(), self.table.skipped)
    }
    pub fn partial(&self) -> bool {
        self.table.skipped != 0
    }
}

#[derive(Clone, Default, Debug)]
pub struct Relation {
    pub place: Place,
    pub sites: Vec<Place>,
    pub alternatives: Vec<Place>,
    pub unresolved: bool,
    pub is_macro: bool,
    pub role: FunctionRole,
    pub via: Option<Via>,
}

pub struct Search<'a> {
    table: &'a Catalog,
    docs: &'a Docs,
    preview: Option<&'a Doc>,
    callers: Option<&'a EditorCallers>,
    macro_files: std::cell::RefCell<HashMap<String, Arc<str>>>,
}
impl crate::preproc::MacroEnv for Search<'_> {
    fn macro_defs(&self, name: &str, origin: &str) -> Vec<Place> {
        Search::macro_defs(self, name, origin)
    }
    fn read_source(&self, path: &str) -> Option<Arc<str>> {
        if let Some(text) = self.macro_files.borrow().get(path) {
            return Some(text.clone());
        }
        let text: Arc<str> = if let Some(doc) = by_path(self.docs, path) {
            Arc::from(doc.text.as_str())
        } else {
            read_macro_file(path)?.into()
        };
        // The cache lives for this lookup only. Keep the worst case bounded
        // even when a project includes many large generated headers.
        let mut files = self.macro_files.borrow_mut();
        if files.len() < 32
            && files.values().map(|s| s.len()).sum::<usize>() + text.len() <= 8 * 1024 * 1024
        {
            files.insert(path.to_owned(), text.clone());
        }
        Some(text)
    }
}

fn read_macro_file(path: &str) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_TEXT as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    source_text(bytes, is_header(path))
}

fn field_type_name(raw: &str) -> Option<String> {
    raw.split(|c: char| !c.is_alphanumeric() && c != '_')
        .rfind(|word| {
            !word.is_empty()
                && !matches!(
                    *word,
                    "const" | "volatile" | "restrict" | "struct" | "class" | "union" | "enum"
                )
        })
        .map(str::to_owned)
}

impl<'a> Search<'a> {
    pub fn find(&self, p: &Place) -> Option<FunctionView<'a>> {
        if let Some(doc) = by_path(self.docs, &p.path) {
            return doc
                .functions
                .iter()
                .filter(|f| f.place.name == p.name)
                .min_by_key(|f| {
                    (
                        f.place.line.abs_diff(p.line),
                        f.place.column.abs_diff(p.column),
                    )
                })
                .map(FunctionView::editor);
        }
        self.table.find(p)
    }
    fn is_rust(&self, path: &str) -> bool {
        by_path(self.docs, path).map_or_else(
            || language(Path::new(path)) == Some("rust"),
            |d| d.lang == "rust",
        )
    }
    fn expanded_call(&self, doc: &Doc, call: &Place) -> Option<crate::preproc::Expansion> {
        crate::preproc::expand_call(self, doc, call)
    }
    pub(crate) fn function_vias(
        &self,
        path: &str,
        function: &Place,
    ) -> HashMap<(usize, usize, String), Via> {
        let mut out = HashMap::new();
        let Some(doc) = by_path(self.docs, path) else {
            if let Some(f) = self.find(function) {
                self.indexed_vias(&f, None, &mut None, |call, name, via| {
                    out.insert((call.line, call.column, name), via);
                });
            }
            return out;
        };
        let Some(func) = doc.functions.iter().find(|f| f.place.same(function)) else {
            return out;
        };
        for call in &func.calls {
            if self.macro_defs(&call.name, &call.path).is_empty() {
                continue;
            }
            let Some(expanded) = self.expanded_call(doc, call) else {
                continue;
            };
            let via = Via {
                macros: expanded.macros.clone(),
                expansion: expanded.text.clone(),
            };
            for name in crate::preproc::called_names(&expanded.text) {
                if name != call.name {
                    out.entry((call.line, call.column, name))
                        .or_insert_with(|| via.clone());
                }
            }
        }
        out
    }
    // Include one unopened file for this lookup only. Its readFile snapshot
    // may contain unsaved edits and must shadow the on-disk catalog.
    fn documents(&self) -> impl Iterator<Item = &'a Doc> {
        self.docs.values().chain(self.preview)
    }
    fn has_document(&self, path: &str) -> bool {
        self.preview.is_some_and(|d| same_path(&d.path, path)) || by_path(self.docs, path).is_some()
    }
    fn candidates(&self, p: &Place, incoming: bool) -> Vec<FunctionView<'a>> {
        let rust = self.is_rust(&p.path);
        let mut list: Vec<_> = if incoming {
            let local = EditorCallers::default();
            self.callers.unwrap_or(&local).matching(self, p, rust)
        } else {
            self.documents()
                .filter(|d| (d.lang == "rust") == rust)
                .flat_map(|d| &d.functions)
                .filter(|f| f.place.name == p.name)
                .map(FunctionView::editor)
                .collect()
        };
        list.extend(self.table.candidates(&p.name, incoming).filter(|f| {
            !self.has_document(&f.place.path)
                && (language(Path::new(&f.place.path)) == Some("rust")) == rust
        }));
        list.sort_by(|a, b| (&a.place.path, a.place.line).cmp(&(&b.place.path, b.place.line)));
        list
    }
    pub fn macro_defs(&self, name: &str, path: &str) -> Vec<Place> {
        if self.is_rust(path) {
            return vec![];
        }
        let visible = |p: &Place| same_path(path, &p.path) || is_header(&p.path);
        let mut found: Vec<_> = self
            .documents()
            .filter(|d| d.lang != "rust")
            .flat_map(|d| &d.macros)
            .filter(|p| p.name == name && visible(p))
            .cloned()
            .chain(
                self.table
                    .macro_defs(name)
                    .filter(|p| visible(p) && !self.has_document(&p.path)),
            )
            .collect();
        found.sort_by(|a, b| {
            (!same_path(path, &a.path), &a.path, a.line).cmp(&(
                !same_path(path, &b.path),
                &b.path,
                b.line,
            ))
        });
        found.dedup();
        found
    }
    // Prototypes are separate from implementations so they never become
    // additional graph nodes or cause spurious definition choices.
    fn declarations(&self, at: &Place, local: bool) -> Vec<Place> {
        let mut matches: Vec<_> = self
            .documents()
            .flat_map(|d| &d.declarations)
            .filter(|d| d.place.name == at.name)
            .map(|d| (d.place.clone(), d.file_local))
            .chain(
                self.table
                    .declarations(&at.name)
                    .filter(|d| !self.has_document(&d.place.path))
                    .map(|d| (d.place, d.file_local)),
            )
            .filter(|(p, file_local)| {
                let same = same_path(&at.path, &p.path);
                if local || *file_local {
                    same
                } else {
                    same || is_header(&p.path)
                }
            })
            .map(|(p, _)| p)
            .collect();
        matches.sort_by(|a, b| {
            (!is_header(&a.path), &a.path, a.line, a.column).cmp(&(
                !is_header(&b.path),
                &b.path,
                b.line,
                b.column,
            ))
        });
        matches.dedup();
        matches
    }

    fn sorted_symbols(&self, at: &Place, mut symbols: Vec<crate::symbols::Extra>) -> Vec<Place> {
        symbols.retain(|s| {
            s.place.name == at.name
                || s.place
                    .name
                    .strip_suffix(&format!(".{}", at.name))
                    .is_some()
                || s.place.name.ends_with(&format!(".{}", at.name))
        });
        let type_like = symbols.iter().any(|s| s.kind == crate::symbols::Kind::Type);
        symbols.sort_by_key(|s| {
            let same = same_path(&at.path, &s.place.path);
            let header = is_header(&s.place.path);
            (
                !same,
                if type_like { !header } else { header },
                s.place.path.clone(),
                s.place.line,
                s.place.column,
            )
        });
        let mut places: Vec<Place> = symbols.into_iter().map(|s| s.place).collect();
        places.dedup();
        places
    }
    pub(crate) fn member_candidates(
        &self,
        at: &Place,
        doc: &Doc,
        word: &str,
        offset: usize,
    ) -> Vec<crate::symbols::Extra> {
        let mut symbols = self.typed_members(at, doc, word, offset, None);
        if symbols.is_empty() {
            let suffix = format!(".{word}");
            symbols.extend(
                doc.symbols
                    .iter()
                    .filter(|s| {
                        s.place.name.ends_with(&suffix)
                            && matches!(
                                s.kind,
                                crate::symbols::Kind::Variable | crate::symbols::Kind::Constant
                            )
                    })
                    .cloned(),
            );
        }
        symbols
    }
    fn typed_members(
        &self,
        at: &Place,
        doc: &Doc,
        word: &str,
        offset: usize,
        tree: Option<&tree_sitter::Tree>,
    ) -> Vec<crate::symbols::Extra> {
        let mut symbols = Vec::new();
        if let Some(key) = doc.member_key_in(word, offset, tree) {
            symbols.extend(self.extra_named(&at.path, &key, false));
        }
        if symbols.is_empty()
            && let Some((mut owner, fields)) = match tree {
                Some(t) => doc.member_chain_in(offset, t),
                None => doc.member_chain(offset),
            }
            && !fields.is_empty()
        {
            if let Some(next) = self
                .extra_named(&at.path, &owner, false)
                .into_iter()
                .find_map(|x| x.ty.and_then(|ty| field_type_name(&ty)))
            {
                owner = next;
            }
            let mut resolved = true;
            for field in &fields[..fields.len() - 1] {
                let key = format!("{owner}.{field}");
                let next = self
                    .extra_named(&at.path, &key, false)
                    .into_iter()
                    .find_map(|x| x.ty.and_then(|ty| field_type_name(&ty)));
                let Some(next) = next else {
                    resolved = false;
                    break;
                };
                owner = next;
            }
            if resolved {
                let key = format!("{owner}.{}", fields.last().unwrap());
                symbols.extend(self.extra_named(&at.path, &key, false));
            }
        }
        symbols
    }
    fn member_navigation(
        &self,
        at: &Place,
        doc: &Doc,
        word: &str,
        offset: usize,
    ) -> Option<Vec<Place>> {
        let symbols = self.member_candidates(at, doc, word, offset);
        if symbols.is_empty() {
            None
        } else {
            Some(self.sorted_symbols(at, symbols))
        }
    }
    fn symbol_navigation(&self, at: &Place) -> Vec<Place> {
        let mut symbols = self.extra_named(&at.path, &at.name, false);
        symbols.extend(self.extra_named(&at.path, &at.name, true));
        if symbols.is_empty() {
            return vec![];
        }
        self.sorted_symbols(at, symbols)
    }
    pub fn navigation(&self, at: &Place) -> (bool, Vec<Place>) {
        self.navigate(at, by_path(self.docs, &at.path), false, None)
    }
    pub fn preview_navigation(
        mut self,
        at: &Place,
        doc: &'a Doc,
        tree: Option<&tree_sitter::Tree>,
    ) -> (bool, Vec<Place>) {
        if by_path(self.docs, &doc.path).is_none() {
            self.preview = Some(doc);
        }
        self.navigate(at, Some(doc), true, tree)
    }
    fn navigate(
        &self,
        at: &Place,
        doc: Option<&Doc>,
        preview: bool,
        tree: Option<&tree_sitter::Tree>,
    ) -> (bool, Vec<Place>) {
        if let Some(d) = doc
            && let Some((word, start)) = d.word_offset(at.line, at.column)
        {
            if preview && d.functions.iter().any(|f| f.place.same(at)) {
                return (false, vec![at.clone()]);
            }
            if d.is_field(start) {
                if preview {
                    // Never turn an unknown field into an unrelated global or
                    // the only field with that spelling in a different type.
                    let fields = self.typed_members(at, d, word, start, tree);
                    if !fields.is_empty()
                        || !d.text[start + word.len()..].trim_start().starts_with('(')
                    {
                        return (false, self.sorted_symbols(at, fields));
                    }
                } else if let Some(targets) = self.member_navigation(at, d, word, start) {
                    return (false, targets);
                }
            } else if let Some(local) = d.binding(word, start) {
                return (false, vec![local.place.clone()]);
            }
        }
        if let Some(f) = doc.and_then(|d| d.functions.iter().find(|f| f.place.same(at))) {
            return (true, self.declarations(at, f.file_local));
        }
        let prototype = doc.and_then(|d| d.declarations.iter().find(|d| d.place.same(at)));
        let mut targets = self.definitions(at);
        if let Some(decl) = prototype {
            if decl.file_local {
                targets.retain(|p| same_path(&p.path, &at.path));
            }
        } else {
            for p in self.macro_defs(&at.name, &at.path) {
                if !targets.contains(&p) {
                    targets.push(p);
                }
            }
            if targets.is_empty() {
                targets = self.symbol_navigation(at);
            }
            if targets.is_empty() {
                let declarations = self.declarations(at, false);
                if !declarations.is_empty() {
                    return (true, declarations);
                }
            }
        }
        (false, targets)
    }

    pub fn definitions(&self, call: &Place) -> Vec<Place> {
        let functions = self.candidates(call, false);
        let shadow = functions
            .iter()
            .any(|f| f.file_local && same_path(&f.place.path, &call.path));
        functions
            .into_iter()
            .filter(|f| {
                if shadow {
                    f.file_local && same_path(&f.place.path, &call.path)
                } else {
                    !f.file_local
                }
            })
            .map(|f| f.place)
            .collect()
    }
    fn qualified_calls(&self, path: &str) -> &[(u32, u32)] {
        by_path(self.docs, path)
            .map_or_else(|| self.table.qualified_calls(path), |d| &d.qualified_calls)
    }
    // A project implementation or macro wins over a library name. Keep the raw
    // call sites in the catalog for navigation, paths and older cached indexes.
    pub fn external_c_call(&self, origin: &Place, target: &Place) -> bool {
        c_library::contains(&target.name)
            && !self.is_rust(&origin.path)
            && self
                .definitions(&Place {
                    path: origin.path.clone(),
                    ..target.clone()
                })
                .is_empty()
            && self.macro_defs(&target.name, &origin.path).is_empty()
    }
    // Test the next layer without resolving all grandchildren. Resolving
    // every outgoing name just to draw a plus is expensive for large drivers.
    pub fn has_calls(&self, center: &Place, incoming: bool) -> bool {
        let Some(f) = self.find(center) else {
            return false;
        };
        if !incoming {
            let qualified = self.qualified_calls(&center.path);
            return f.sites(None).any(|p| {
                qualified
                    .binary_search(&(p.line as u32, p.column as u32))
                    .is_ok()
                    || !self.external_c_call(center, &p)
            });
        }
        self.incoming(f).next().is_some()
    }
    fn incoming(&self, f: FunctionView<'a>) -> impl Iterator<Item = FunctionView<'a>> {
        let center = f.place;
        let shadow: HashSet<_> = self
            .candidates(&center, false)
            .into_iter()
            .filter(|d| d.file_local)
            .map(|d| key(&d.place.path))
            .collect();
        self.candidates(&center, true)
            .into_iter()
            .filter(move |caller| {
                same_path(&caller.place.path, &center.path)
                    || (!f.file_local && !shadow.contains(&key(&caller.place.path)))
            })
    }
    pub fn calls(&self, center: &Place, incoming: bool) -> Vec<Relation> {
        self.relations(center, incoming, false)
    }
    pub fn graph_calls(&self, center: &Place, incoming: bool) -> Vec<Relation> {
        self.relations(center, incoming, true)
    }
    fn incoming_sites(
        &self,
        caller: &FunctionView<'a>,
        target: &str,
        disk: &mut Option<Doc>,
    ) -> (Vec<Place>, Option<Via>) {
        let mut sites: Vec<Place> = caller.sites(Some(target)).collect();
        let mut via = None;
        if let Some(doc) = by_path(self.docs, &caller.place.path)
            && let Some(function) = doc.functions.iter().find(|f| f.place.same(&caller.place))
        {
            for call in &function.calls {
                if call.name == target {
                    continue;
                }
                let Some(expanded) = self.expanded_call(doc, call) else {
                    continue;
                };
                if crate::preproc::called_names(&expanded.text)
                    .iter()
                    .any(|name| name == target)
                {
                    if !sites
                        .iter()
                        .any(|p| p.line == call.line && p.column == call.column)
                    {
                        sites.push(call.clone());
                    }
                    via.get_or_insert_with(|| Via {
                        macros: expanded.macros.clone(),
                        expansion: expanded.text.clone(),
                    });
                }
            }
        }
        if via.is_none() && !sites.is_empty() {
            self.indexed_vias(caller, Some(target), disk, |_, _, v| {
                via = Some(v);
            });
        }
        (sites, via)
    }
    fn relations(&self, center: &Place, incoming: bool, graph: bool) -> Vec<Relation> {
        let Some(f) = self.find(center) else {
            return vec![];
        };
        if incoming {
            // Candidates are sorted by source path. Keep just the current
            // file while collecting macro evidence across adjacent callers.
            let mut disk = None;
            self.incoming(f)
                // Path analysis uses the 81st result to signal its own
                // bounded search. The interactive graph pages every edge.
                .take(if graph { usize::MAX } else { 81 })
                .map(|caller| {
                    let (sites, via) = self.incoming_sites(&caller, &center.name, &mut disk);
                    Relation {
                        sites,
                        place: caller.place,
                        role: caller.role,
                        via,
                        ..Relation::default()
                    }
                })
                .collect()
        } else {
            let vias = self.function_vias(&f.place.path, &f.place);
            let mut out: Vec<Relation> = Vec::new();
            let mut seen = HashMap::<String, usize>::new();
            let rust = self.is_rust(&f.place.path);
            let source = by_path(self.docs, &f.place.path);
            let mut hidden = HashSet::new();
            let qualified = self.qualified_calls(&f.place.path);
            for c in f.sites(None) {
                let mut calls: Vec<(Place, Option<Via>)> = Vec::new();
                let direct_via = vias.get(&(c.line, c.column, c.name.clone())).cloned();
                calls.push((c.clone(), direct_via));
                if !rust
                    && source.is_some()
                    && self.definitions(&c).is_empty()
                    && !self.macro_defs(&c.name, &c.path).is_empty()
                    && let Some(doc) = source
                    && let Some(expanded) = self.expanded_call(doc, &c)
                {
                    let via = Via {
                        macros: expanded.macros.clone(),
                        expansion: expanded.text.clone(),
                    };
                    for name in crate::preproc::called_names(&expanded.text) {
                        let target = Place {
                            name: name.clone(),
                            ..c.clone()
                        };
                        if name != c.name && !self.definitions(&target).is_empty() {
                            calls.push((target, Some(via.clone())));
                        }
                    }
                }
                for (c, via) in calls {
                    // Member and non-std namespace calls can share the final identifier
                    // with libc, even in a function that also calls the real libc symbol.
                    let library = graph
                        && !rust
                        && c_library::contains(&c.name)
                        && qualified
                            .binary_search(&(c.line as u32, c.column as u32))
                            .is_err();
                    if library && hidden.contains(&c.name) {
                        continue;
                    }
                    if let Some(&i) = seen.get(c.name.as_str()) {
                        if !library || !out[i].unresolved || !out[i].alternatives.is_empty() {
                            out[i].sites.push(c);
                            if out[i].via.is_none() {
                                out[i].via = via;
                            }
                        }
                    } else if graph || out.len() < 81 {
                        let mut defs = self.definitions(&c);
                        let mut is_macro = false;
                        if defs.is_empty() && !rust {
                            defs = self.macro_defs(&c.name, &c.path);
                            is_macro = !defs.is_empty();
                            if library && !is_macro {
                                hidden.insert(c.name);
                                continue;
                            }
                        }
                        let target_place = if defs.len() == 1 {
                            defs[0].clone()
                        } else {
                            c.clone()
                        };
                        let role = if is_macro {
                            FunctionRole::Normal
                        } else if defs.len() == 1 {
                            self.find(&target_place)
                                .map_or(FunctionRole::Normal, |f| f.role)
                        } else {
                            FunctionRole::Normal
                        };
                        seen.insert(c.name.clone(), out.len());
                        out.push(Relation {
                            place: target_place,
                            sites: vec![c],
                            unresolved: defs.len() != 1,
                            is_macro,
                            role,
                            alternatives: if defs.len() > 1 { defs } else { vec![] },
                            via,
                        });
                    }
                }
            }
            out
        }
    }
}
