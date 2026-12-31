//! A versioned, local symbol snapshot. Never persist editor text or source lines.
use super::*;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::io::{self, BufWriter, Write};

use crate::symbols::{Extra, Kind};
const FORMAT: u32 = 4;
const LIMIT: u64 = 64 * 1024 * 1024;
type Site = (String, usize, usize);
#[derive(Deserialize)]
struct Symbol(Site, bool, usize, usize, Vec<Site>);

/// Reasons a saved snapshot cannot be used. The UI maps these to actionable
/// text and never overwrites a damaged or foreign cache automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheFailure {
    Corrupt,
    UnsupportedFormat,
    WrongWorkspace,
    TooLarge,
    Permission,
    Io,
}
impl std::fmt::Display for CacheFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Corrupt => "corrupt",
            Self::UnsupportedFormat => "unsupported format",
            Self::WrongWorkspace => "wrong workspace",
            Self::TooLarge => "too large",
            Self::Permission => "permission denied",
            Self::Io => "io error",
        })
    }
}
impl From<io::Error> for CacheFailure {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Self::Permission,
            io::ErrorKind::InvalidData => Self::Corrupt,
            _ => Self::Io,
        }
    }
}
impl From<serde_json::Error> for CacheFailure {
    fn from(_: serde_json::Error) -> Self {
        Self::Corrupt
    }
}

// Keep each file's arrays in the input buffer, decoding one file at a time.
// This also permits legacy snapshots with fields in any order.
#[derive(Deserialize)]
struct Snapshot<'a> {
    format: u32,
    #[serde(default)]
    stamps: BTreeMap<String, (u64, u64)>,
    #[serde(default)]
    qualified_calls: BTreeMap<String, Vec<(u32, u32)>>,
    root: String,
    scope: Vec<String>,
    skipped: usize,
    #[serde(default)]
    skipped_reasons: BTreeMap<String, usize>,
    #[serde(default)]
    has_roles: bool,
    #[serde(borrow)]
    files: Vec<(String, &'a RawValue)>,
    #[serde(default, borrow)]
    roles: BTreeMap<String, &'a RawValue>,
    #[serde(default, borrow)]
    macros: BTreeMap<String, &'a RawValue>,
    #[serde(default, borrow)]
    declarations: BTreeMap<String, &'a RawValue>,
    #[serde(default, borrow)]
    symbols: BTreeMap<String, &'a RawValue>,
}

fn tag(root: &Path) -> u64 {
    key(&root.to_string_lossy())
        .bytes()
        .fold(14695981039346656037u64, |n, b| {
            (n ^ u64::from(b)).wrapping_mul(1099511628211)
        })
}

fn app_data() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::NotFound.into())
}

/// Keep the index next to the opened project so it survives plugin upgrades.
pub(super) fn location(root: &Path) -> io::Result<PathBuf> {
    let name = root
        .file_name()
        .filter(|name| !name.is_empty())
        .ok_or(io::ErrorKind::NotFound)?;
    let parent = root.parent().ok_or(io::ErrorKind::NotFound)?;
    if parent.as_os_str().is_empty() {
        return legacy_location(root);
    }
    let folder = format!("{}.codescope", name.to_string_lossy());
    Ok(parent.join(folder).join("index.json"))
}

/// Older releases stored caches under LocalAppData. Read them as a fallback
/// and keep per-project reading preferences there as well.
pub(super) fn legacy_location(root: &Path) -> io::Result<PathBuf> {
    Ok(app_data()?
        .join("CodeScope")
        .join("indexes")
        .join(format!("{:016x}.json", tag(root))))
}

pub(super) fn settings_location(root: &Path) -> io::Result<PathBuf> {
    Ok(app_data()?
        .join("CodeScope")
        .join("projects")
        .join(format!("{:016x}.json", tag(root))))
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn place((name, line, column): Site) -> io::Result<Place> {
    if name.is_empty()
        || name.contains(['\0', '\n', '\r'])
        || !(1..=MAX_TEXT + 1).contains(&line)
        || !(1..=MAX_TEXT + 1).contains(&column)
    {
        return Err(invalid());
    }
    Ok(Place {
        path: String::new(),
        name,
        line,
        column,
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(())
}

pub(super) fn load(root: &Path) -> Result<Option<Catalog>, CacheFailure> {
    let primary = location(root)?;
    let (file, legacy) = match fs::File::open(&primary) {
        Ok(f) => (f, false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match legacy_location(root).and_then(fs::File::open) {
                Ok(f) => (f, true),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
        Err(e) => return Err(e.into()),
    };
    let size = file.metadata()?.len();
    if size > LIMIT {
        return Err(CacheFailure::TooLarge);
    }
    let mut data = Vec::with_capacity(size as usize + 1);
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(CacheFailure::TooLarge);
    }
    let mut saved: Snapshot = serde_json::from_slice(&data)?;
    let root_key = key(&root.to_string_lossy());
    if saved.root != root_key {
        return Err(CacheFailure::WrongWorkspace);
    }
    if !matches!(saved.format, 1..=FORMAT) {
        return Err(CacheFailure::UnsupportedFormat);
    }
    if !valid_scope(&saved.scope) {
        return Err(CacheFailure::Corrupt);
    }
    let mut table = Catalog::new(saved.scope, saved.skipped);
    table.skipped_reasons = saved.skipped_reasons;
    table.legacy = saved.format == 1;
    table.missing_declarations = saved.format < 3;
    table.missing_extras = saved.format < 4;
    table.missing_roles = !saved.has_roles;
    for (relative, symbols) in saved.files {
        let rel = Path::new(&relative);
        if relative.is_empty()
            || relative.contains([':', '\0', '\r', '\n'])
            || !rel.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(CacheFailure::Corrupt);
        }
        if !table.scope.is_empty()
            && !table.scope.iter().any(|name| {
                let mut parts = rel.components();
                parts
                    .next()
                    .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(name.as_str()))
                    && parts.next().is_some()
            })
        {
            return Err(CacheFailure::Corrupt);
        }
        let path = root.join(rel);
        let path = path.to_str().ok_or(CacheFailure::Corrupt)?;
        if !in_scope(root, Path::new(path)) {
            return Err(CacheFailure::Corrupt);
        }
        let symbols: Vec<Symbol> = serde_json::from_str(symbols.get())?;
        let mut functions = Vec::with_capacity(symbols.len());
        for Symbol(at, file_local, start, end, sites) in symbols {
            if start > end || end > MAX_TEXT {
                return Err(CacheFailure::Corrupt);
            }
            let calls = sites
                .into_iter()
                .map(place)
                .collect::<Result<_, io::Error>>()?;
            functions.push(Function {
                place: place(at).map_err(CacheFailure::from)?,
                file_local,
                role: FunctionRole::Normal,
                start,
                end,
                calls,
            });
        }
        let macros = saved
            .macros
            .remove(&relative)
            .map(|v| serde_json::from_str::<Vec<Site>>(v.get()))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(place)
            .collect::<Result<Vec<_>, io::Error>>()?;
        let declarations = saved
            .declarations
            .remove(&relative)
            .map(|v| serde_json::from_str::<Vec<(Site, bool)>>(v.get()))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(|(s, file_local)| {
                Ok(Declaration {
                    place: place(s).map_err(CacheFailure::from)?,
                    file_local,
                })
            })
            .collect::<Result<Vec<_>, CacheFailure>>()?;
        if (language(Path::new(path)) == Some("rust")
            && (!macros.is_empty() || !declarations.is_empty()))
            || (saved.format < 3 && !declarations.is_empty())
        {
            return Err(CacheFailure::Corrupt);
        }
        type SymbolData = (Site, Kind, bool, Option<String>);
        let extras = saved
            .symbols
            .remove(&relative)
            .map(|v| serde_json::from_str::<Vec<SymbolData>>(v.get()))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(|(s, kind, file_local, ty)| {
                if !matches!(
                    kind,
                    Kind::Variable | Kind::Type | Kind::Constant | Kind::Macro
                ) || ty.as_ref().is_some_and(|t| {
                    t.is_empty() || t.len() > 160 || t.contains(['\0', '\n', '\r'])
                }) {
                    return Err(CacheFailure::Corrupt);
                }
                Ok(Extra {
                    place: place(s).map_err(CacheFailure::from)?,
                    kind,
                    file_local,
                    ty,
                })
            })
            .collect::<Result<Vec<_>, CacheFailure>>()?;
        let first = functions.len();
        let function_count = first;
        table
            .insert(path.to_owned(), functions, macros, declarations, extras)
            .ok_or(CacheFailure::Corrupt)?;
        if let Some(raw) = saved.roles.remove(&relative) {
            let roles: Vec<u8> = serde_json::from_str(raw.get())?;
            if roles.len() != function_count || roles.iter().any(|&code| code > 4) {
                return Err(CacheFailure::Corrupt);
            }
            let file = table.files.last().unwrap();
            let start = file.functions.start;
            for (entry, code) in table.functions[start..].iter_mut().zip(roles) {
                entry.role = FunctionRole::from_code(code);
            }
        }
        if saved.format == FORMAT {
            let file = table.files.last_mut().unwrap();
            file.stamp = saved.stamps.remove(&relative);
            if let Some(mut qualified) = saved.qualified_calls.remove(&relative) {
                qualified.sort_unstable();
                file.qualified_calls = qualified.into_boxed_slice();
            }
        }
    }
    if !saved.macros.is_empty()
        || !saved.declarations.is_empty()
        || !saved.symbols.is_empty()
        || !saved.roles.is_empty()
    {
        return Err(CacheFailure::Corrupt);
    }
    // Migrate an older LocalAppData cache beside the project for later upgrades.
    if legacy {
        let _ = write_atomic(&primary, &data);
    }
    drop(data);
    table.finish();
    Ok(Some(table))
}

pub(super) struct Pending {
    tmp: PathBuf,
    path: PathBuf,
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}
impl Pending {
    pub(super) fn commit(self) -> io::Result<()> {
        fs::rename(&self.tmp, &self.path)
    }
}

// Stream the format-4 representation from borrowed data. Keep the old
// snapshot available for queries and only publish a fully synced replacement.
#[derive(Serialize)]
struct Output<'a> {
    format: u32,
    root: String,
    scope: &'a [String],
    skipped: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    skipped_reasons: &'a BTreeMap<String, usize>,
    has_roles: bool,
    stamps: BTreeMap<&'a str, (u64, u64)>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    qualified_calls: BTreeMap<&'a str, &'a [(u32, u32)]>,
    files: Files<'a>,
    roles: BTreeMap<&'a str, Vec<u8>>,
    macros: BTreeMap<&'a str, Sites<'a>>,
    declarations: BTreeMap<&'a str, Prototypes<'a>>,
    symbols: BTreeMap<&'a str, Extras<'a>>,
}
struct Extras<'a>(&'a Catalog, &'a [catalog::ExtraSite]);
impl Serialize for Extras<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.1.iter().map(|x| {
            (
                self.0.location(x.at),
                x.kind,
                x.file_local,
                self.0.type_of(x),
            )
        }))
    }
}
struct Files<'a>(&'a Catalog, Vec<&'a str>);
struct Functions<'a>(&'a Catalog, &'a [catalog::Entry]);
struct Sites<'a>(&'a Catalog, &'a [catalog::Site]);
struct Prototypes<'a>(&'a Catalog, &'a [catalog::Prototype]);

impl Serialize for Files<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.files.iter().zip(&self.1).map(|(f, name)| {
            (
                name,
                Functions(self.0, &self.0.functions[f.functions.clone()]),
            )
        }))
    }
}
impl Serialize for Functions<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.1.iter().map(|f| {
            (
                self.0.location(f.at),
                f.file_local,
                f.start,
                f.end,
                Sites(self.0, self.0.calls_of(f)),
            )
        }))
    }
}
impl Serialize for Sites<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.1.iter().map(|&p| self.0.location(p)))
    }
}
impl Serialize for Prototypes<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.1.iter().map(|d| (self.0.location(d.at), d.file_local)))
    }
}

struct Limited<'a, W> {
    inner: W,
    remaining: u64,
    stop: &'a AtomicBool,
}
impl<W: Write> Write for Limited<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // write_all retries Interrupted. Return a terminal error on cancellation.
        if self.stop.load(Ordering::Relaxed) || buf.len() as u64 > self.remaining {
            return Err(invalid());
        }
        let n = self.inner.write(buf)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub(super) fn prepare(root: &Path, table: &Catalog, stop: &AtomicBool) -> io::Result<Pending> {
    let root_key = key(&root.to_string_lossy());
    let mut stamps = BTreeMap::new();
    let mut qualified_calls = BTreeMap::new();
    let mut names = Vec::with_capacity(table.files.len());
    let mut macros = BTreeMap::new();
    let mut declarations = BTreeMap::new();
    let mut symbols = BTreeMap::new();
    let mut roles = BTreeMap::new();
    for file in &table.files {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let name = Path::new(table.file_path(file))
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(invalid)?;
        names.push(name);
        roles.insert(
            name,
            table.functions[file.functions.clone()]
                .iter()
                .map(|entry| entry.role.code())
                .collect::<Vec<u8>>(),
        );
        if let Some(s) = file.stamp {
            stamps.insert(name, s);
        }
        if !file.qualified_calls.is_empty() {
            qualified_calls.insert(name, &*file.qualified_calls);
        }
        if !file.extras.is_empty() {
            symbols.insert(name, Extras(table, &table.extras[file.extras.clone()]));
        }
        if !file.macros.is_empty() {
            macros.insert(name, Sites(table, &table.macros[file.macros.clone()]));
        }
        if !file.declarations.is_empty() {
            declarations.insert(
                name,
                Prototypes(table, &table.declarations[file.declarations.clone()]),
            );
        }
    }
    let output = Output {
        format: FORMAT,
        root: root_key,
        scope: &table.scope,
        skipped: table.skipped,
        skipped_reasons: &table.skipped_reasons,
        has_roles: true,
        stamps,
        qualified_calls,
        files: Files(table, names),
        roles,
        macros,
        declarations,
        symbols,
    };
    let primary = location(root)?;
    let path = if let Some(parent) = primary.parent() {
        match fs::create_dir_all(parent) {
            Ok(()) => primary,
            Err(_) => legacy_location(root)?,
        }
    } else {
        legacy_location(root)?
    };
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let pending = Pending { tmp, path };
    {
        let mut out = BufWriter::with_capacity(
            65536,
            Limited {
                inner: &mut file,
                remaining: LIMIT,
                stop,
            },
        );
        serde_json::to_writer(&mut out, &output)?;
        out.flush()?;
    }
    file.sync_all()?;
    drop(file);
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streamed_output_rejects_excess_and_cancellation_before_writing() {
        let stop = AtomicBool::new(false);
        let mut out = Limited {
            inner: Vec::new(),
            remaining: 4,
            stop: &stop,
        };
        out.write_all(b"one").unwrap();
        assert!(out.write_all(b"XX").is_err());
        assert_eq!(out.remaining, 1);
        stop.store(true, Ordering::Relaxed);
        assert!(out.write_all(b"Z").is_err());
        assert_eq!(out.inner, b"one");
    }

    #[test]
    fn cache_lives_beside_the_project_with_legacy_fallback() {
        let root = Path::new(r"D:\work\project");
        assert_eq!(
            location(root).unwrap(),
            Path::new(r"D:\work\project.codescope\index.json")
        );
        if let Ok(path) = legacy_location(root) {
            assert!(
                path.to_string_lossy()
                    .replace('\\', "/")
                    .contains("/CodeScope/indexes/")
            );
        }
        if let Ok(path) = settings_location(root) {
            assert!(
                path.to_string_lossy()
                    .replace('\\', "/")
                    .contains("/CodeScope/projects/")
            );
        }
    }

    #[test]
    fn cached_coordinates_must_fit_the_source_before_packing() {
        assert!(place(("f".into(), 0, 1)).is_err());
        assert!(place(("f".into(), 1, usize::MAX)).is_err());
        assert!(place(("f".into(), MAX_TEXT + 1, 1)).is_ok());
    }
}
