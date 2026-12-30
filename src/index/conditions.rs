//! Per-profile ranges. Keep only changes of state, never the source.
use super::*;
use crate::preproc::{Branches, State};

type Ranges = HashMap<String, Vec<(u32, State)>>;

#[derive(Default)]
pub struct Conditions {
    disk: Arc<Ranges>,
    editors: Ranges,
    pub partial: bool,
}
impl Conditions {
    fn ranges(&self, path: &str) -> &[(u32, State)] {
        self.editors
            .get(path)
            .or_else(|| self.disk.get(path))
            .map_or(&[], Vec::as_slice)
    }
    // An opened editor often just repeats the indexed file's guards.
    // Only compare the overlay paths when the shared disk map is unchanged.
    pub fn same_filter(&self, old: &Self) -> bool {
        Arc::ptr_eq(&self.disk, &old.disk)
            && self.partial == old.partial
            && self
                .editors
                .keys()
                .chain(old.editors.keys())
                .all(|path| self.ranges(path) == old.ranges(path))
    }
    pub fn state(&self, p: &Place) -> State {
        let rows = self.ranges(&key(&p.path));
        let i = rows.partition_point(|(n, _)| *n <= p.line as u32);
        if i == 0 { State::On } else { rows[i - 1].1 }
    }
    fn spans(text: &str, flags: &str) -> Vec<(u32, State)> {
        if !text.contains('#') {
            return Vec::new();
        }
        let mut prev = State::On;
        let mut spans = vec![];
        for (i, s) in Branches::analyze(text, flags).lines.into_iter().enumerate() {
            if s != prev {
                spans.push(((i + 1) as u32, s));
                prev = s;
            }
        }
        spans
    }
    pub fn filter(&self, relations: &mut Vec<Relation>) -> bool {
        let mut unknown = self.partial;
        relations.retain_mut(|r| {
            r.sites.retain(|p| {
                let state = self.state(p);
                unknown |= state == State::Unknown;
                state != State::Off
            });
            if r.sites.is_empty() {
                return false;
            }
            if r.unresolved {
                if r.alternatives.is_empty() {
                    r.place = r.sites[0].clone();
                } else {
                    r.alternatives.retain(|p| self.state(p) != State::Off);
                    if r.alternatives.len() == 1 {
                        r.place = r.alternatives.pop().unwrap();
                        r.unresolved = false;
                    } else {
                        unknown = true;
                        r.place = r.sites[0].clone();
                    }
                }
            }
            let state = self.state(&r.place);
            unknown |= state == State::Unknown;
            state != State::Off
        });
        unknown
    }
}

pub struct Task {
    stop: Arc<AtomicBool>,
    rx: Receiver<Conditions>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Task {
    pub fn poll(&self) -> Option<Conditions> {
        match self.rx.try_recv() {
            Ok(map) => Some(map),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Conditions {
                partial: true,
                ..Default::default()
            }),
        }
    }
}
impl Index {
    pub fn conditions(&self, docs: &Docs, flags: String, previous: Option<&Conditions>) -> Task {
        // Editing a buffer only replaces transient ranges. Never retain its text.
        let base = previous.map(|c| (c.disk.clone(), c.partial));
        let table = self.table.clone();
        let opened: Vec<_> = docs
            .values()
            .filter(|d| d.lang != "rust")
            .map(|d| (d.path.clone(), d.text.clone()))
            .collect();
        let root = self
            .root
            .clone()
            .filter(|_| self.authorized && self.complete);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Conditions::default();
            for (path, text) in opened {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                // An empty overlay also shadows all on-disk guards.
                out.editors
                    .insert(key(&path), Conditions::spans(&text, &flags));
            }
            if let Some((disk, partial)) = base {
                out.disk = disk;
                out.partial = partial;
            } else if let Some(root) = root {
                let Ok(real) = root.canonicalize() else {
                    out.partial = true;
                    let _ = tx.send(out);
                    return;
                };
                let mut ranges = Ranges::new();
                for f in &table.files {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if f.functions.is_empty() {
                        continue;
                    }
                    let path = table.file_path(f);
                    let file = Path::new(path);
                    if language(file) == Some("rust") {
                        continue;
                    }
                    if let Some(text) = read_source(file, &real) {
                        let spans = Conditions::spans(&text, &flags);
                        if !spans.is_empty() {
                            ranges.insert(key(path), spans);
                        }
                    } else {
                        out.partial = true;
                    }
                }
                out.disk = Arc::new(ranges);
            }
            let _ = tx.send(out);
        });
        Task { stop, rx }
    }
}

#[cfg(test)]
#[test]
fn editing_out_a_guard_shadows_then_restores_disk_conditions() {
    let index = Index::default();
    let path = "D:/switch.c";
    let site = Place {
        path: path.into(),
        line: 2,
        column: 1,
        name: "call".into(),
    };
    let mut disk = Conditions::default();
    Arc::make_mut(&mut disk.disk)
        .insert(key(path), Conditions::spans("#if 0\ncall();\n#endif", ""));
    assert_eq!(disk.state(&site), State::Off);
    let docs = Docs::from([(1, Doc::new(path, "c", "\ncall();".into(), 2))]);
    let update = |docs: &Docs, previous: &Conditions| {
        let task = index.conditions(docs, String::new(), Some(previous));
        task.rx.recv_timeout(Duration::from_secs(5)).unwrap()
    };
    let edited = update(&docs, &disk);
    assert!(Arc::ptr_eq(&edited.disk, &disk.disk));
    assert_eq!(edited.state(&site), State::On);
    assert!(!edited.same_filter(&disk));
    let closed = update(&Docs::new(), &edited);
    assert_eq!(closed.state(&site), State::Off);
    assert!(closed.same_filter(&disk));
    assert!(!closed.same_filter(&edited));
}
