//! Per-profile ranges. Keep only changes of state, never the source.
use super::*;
use crate::preproc::{Branches, State};

#[derive(Default)]
pub struct Conditions {
    ranges: HashMap<String, Vec<(u32, State)>>,
    pub partial: bool,
}
impl Conditions {
    pub fn state(&self, p: &Place) -> State {
        let Some(rows) = self.ranges.get(&key(&p.path)) else {
            return State::On;
        };
        let i = rows.partition_point(|(n, _)| *n <= p.line as u32);
        if i == 0 { State::On } else { rows[i - 1].1 }
    }
    fn add(&mut self, path: &str, text: &str, flags: &str) {
        if !text.contains('#') {
            return;
        }
        let mut prev = State::On;
        let mut spans = vec![];
        for (i, s) in Branches::analyze(text, flags).lines.into_iter().enumerate() {
            if s != prev {
                spans.push(((i + 1) as u32, s));
                prev = s;
            }
        }
        if !spans.is_empty() {
            self.ranges.insert(key(path), spans);
        }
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
    pub fn conditions(&self, docs: &Docs, flags: String) -> Task {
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
            let mut shadow = HashSet::new();
            for (path, text) in opened {
                shadow.insert(key(&path));
                out.add(&path, &text, &flags);
            }
            if let Some(real) = root.and_then(|p| p.canonicalize().ok()) {
                for f in &table.files {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if shadow.contains(table.normalized_path(f)) || f.functions.is_empty() {
                        continue;
                    }
                    let path = table.file_path(f);
                    let file = Path::new(path);
                    if language(file) == Some("rust") {
                        continue;
                    }
                    if let Some(text) = read_source(file, &real) {
                        out.add(path, &text, &flags);
                    } else {
                        out.partial = true;
                    }
                }
            }
            let _ = tx.send(out);
        });
        Task { stop, rx }
    }
}
