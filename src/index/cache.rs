//! A versioned, local symbol snapshot. Never persist editor text or source lines.
use super::*;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

const FORMAT: u32 = 3;
const LIMIT: u64 = 64 * 1024 * 1024;
type Site = (String, usize, usize);
#[derive(Serialize, Deserialize)]
struct Symbol(Site, bool, usize, usize, Vec<Site>);
#[derive(Serialize, Deserialize)]
struct Snapshot {
    format: u32,
    root: String,
    scope: Vec<String>,
    skipped: usize,
    files: Vec<(String, Vec<Symbol>)>,
    #[serde(default)]
    macros: std::collections::BTreeMap<String, Vec<Site>>,
    #[serde(default)]
    declarations: std::collections::BTreeMap<String, Vec<(Site, bool)>>,
}

fn location(root: &Path) -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::NotFound)?;
    let name = key(&root.to_string_lossy());
    // Stable filename only. Also verify the full workspace key on every read.
    let tag = name.bytes().fold(14695981039346656037u64, |n, b| {
        (n ^ u64::from(b)).wrapping_mul(1099511628211)
    });
    Ok(base
        .join("CodeScope")
        .join("indexes")
        .join(format!("{tag:016x}.json")))
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn site(p: &Place) -> Site {
    (p.name.clone(), p.line, p.column)
}
fn place(path: &str, (name, line, column): Site) -> io::Result<Place> {
    if name.is_empty()
        || name.contains(['\0', '\n', '\r'])
        || !(1..=MAX_TEXT + 1).contains(&line)
        || !(1..=MAX_TEXT + 1).contains(&column)
    {
        return Err(invalid());
    }
    Ok(Place {
        path: path.to_owned(),
        name,
        line,
        column,
    })
}

pub(super) fn load(root: &Path) -> io::Result<Option<Catalog>> {
    let file = match fs::File::open(location(root)?) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() > LIMIT {
        return Err(invalid());
    }
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(invalid());
    }
    let mut saved: Snapshot = serde_json::from_slice(&data)?;
    let root_key = key(&root.to_string_lossy());
    if !matches!(saved.format, 1..=FORMAT) || saved.root != root_key {
        return Err(invalid());
    }
    if parse_scope(&saved.scope.join(";")).as_ref() != Some(&saved.scope) {
        return Err(invalid());
    }
    let mut table = Catalog {
        scope: saved.scope,
        legacy: saved.format == 1,
        missing_declarations: saved.format < 3,
        skipped: saved.skipped,
        ..Default::default()
    };
    for (relative, symbols) in saved.files {
        let rel = Path::new(&relative);
        if relative.is_empty()
            || relative.contains([':', '\0', '\r', '\n'])
            || !rel.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(invalid());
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
            return Err(invalid());
        }
        let path = root.join(rel);
        let path = path.to_str().ok_or_else(invalid)?;
        if !in_scope(root, Path::new(path)) || table.files.contains_key(&key(path)) {
            return Err(invalid());
        }
        let mut functions = Vec::with_capacity(symbols.len());
        for Symbol(at, file_local, start, end, sites) in symbols {
            if start > end || end > MAX_TEXT {
                return Err(invalid());
            }
            let calls = sites
                .into_iter()
                .map(|s| place(path, s))
                .collect::<io::Result<_>>()?;
            functions.push(Function {
                place: place(path, at)?,
                file_local,
                start,
                end,
                calls,
            });
        }
        let macros = saved
            .macros
            .remove(&relative)
            .unwrap_or_default()
            .into_iter()
            .map(|s| place(path, s))
            .collect::<io::Result<Vec<_>>>()?;
        let declarations = saved
            .declarations
            .remove(&relative)
            .unwrap_or_default()
            .into_iter()
            .map(|(s, file_local)| {
                Ok(Declaration {
                    place: place(path, s)?,
                    file_local,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        if (language(Path::new(path)) == Some("rust")
            && (!macros.is_empty() || !declarations.is_empty()))
            || (saved.format < 3 && !declarations.is_empty())
        {
            return Err(invalid());
        }
        table.insert(path, functions, macros, declarations);
    }
    if !saved.macros.is_empty() || !saved.declarations.is_empty() {
        return Err(invalid());
    }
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

pub(super) fn prepare(root: &Path, table: &Catalog, stop: &AtomicBool) -> io::Result<Pending> {
    let root_key = key(&root.to_string_lossy());
    let mut files = Vec::with_capacity(table.files.len());
    let mut macros = std::collections::BTreeMap::new();
    let mut declarations = std::collections::BTreeMap::new();
    let mut prototypes: HashMap<String, Vec<&Declaration>> = HashMap::new();
    for d in table.declarations.values().flatten() {
        prototypes.entry(key(&d.place.path)).or_default().push(d);
    }
    let mut grouped: HashMap<String, Vec<&Place>> = HashMap::new();
    for def in table.macros.values().flatten() {
        grouped.entry(key(&def.path)).or_default().push(def);
    }
    for (k, entries) in &table.files {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let defs = grouped.remove(k);
        let decls = prototypes.remove(k);
        let relative = if let Some(d) = decls.as_ref().and_then(|v| v.first()) {
            Path::new(&d.place.path).strip_prefix(root)
        } else if let Some(p) = defs.as_ref().and_then(|d| d.first()) {
            Path::new(&p.path).strip_prefix(root)
        } else if let Some(f) = entries.first() {
            Path::new(&f.place.path).strip_prefix(root)
        } else {
            Path::new(k).strip_prefix(&root_key)
        }
        .map_err(|_| invalid())?
        .to_string_lossy()
        .into_owned();
        let symbols = entries
            .iter()
            .map(|f| {
                Symbol(
                    site(&f.place),
                    f.file_local,
                    f.start,
                    f.end,
                    f.calls.iter().map(site).collect(),
                )
            })
            .collect();
        if let Some(defs) = defs {
            let mut sites: Vec<_> = defs.into_iter().map(site).collect();
            sites.sort_by_key(|s| s.1);
            macros.insert(relative.clone(), sites);
        }
        if let Some(decls) = decls {
            let mut sites: Vec<_> = decls
                .into_iter()
                .map(|d| (site(&d.place), d.file_local))
                .collect();
            sites.sort_by_key(|(s, _)| (s.1, s.2));
            declarations.insert(relative.clone(), sites);
        }
        files.push((relative, symbols));
    }
    let snapshot = Snapshot {
        format: FORMAT,
        root: root_key,
        scope: table.scope.clone(),
        skipped: table.skipped,
        files,
        macros,
        declarations,
    };
    let bytes = serde_json::to_vec(&snapshot)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    if stop.load(Ordering::Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let path = location(root)?;
    fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let pending = Pending { tmp, path };
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    Ok(pending)
}
