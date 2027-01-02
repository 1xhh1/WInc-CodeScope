//! A projection of direct neighbours. Graph indices and the complete call
//! tree never change when folding a group or switching projections.
use super::*;
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum GroupBy {
    #[default]
    None,
    Directory,
    File,
    Prefix,
}
impl GroupBy {
    pub fn label(self, l: crate::locale::Lang) -> &'static str {
        match self {
            Self::None => l.text("Off", "不分组"),
            Self::Directory => l.text("Folder", "目录"),
            Self::File => l.text("File", "文件"),
            Self::Prefix => l.text("Prefix", "前缀"),
        }
    }
}
#[derive(Default)]
pub struct GroupState {
    pub all: bool,
    // Store keys, not sorted indices. Filtering or asynchronous reordering
    // must not transfer a folded group to a different file.
    exceptions: [BTreeSet<String>; 2],
    pub generation: u64,
}
impl GroupState {
    pub fn set_all(&mut self, open: bool) {
        self.all = open;
        self.exceptions = Default::default();
        self.generation = self.generation.wrapping_add(1);
    }
    fn open(&self, dir: Direction, key: &str) -> bool {
        self.all ^ self.exceptions[dir.slot()].contains(key)
    }
}
pub struct Bucket {
    pub name: String,
    pub count: usize,
    pub sites: usize,
    pub open: bool,
    pub first: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupRow {
    Header(usize),
    Node(usize),
}
#[derive(Default)]
pub struct Grouped {
    pub groups: Vec<Bucket>,
    pub rows: Vec<GroupRow>,
}
impl Grouped {
    pub fn location(&self, at: usize) -> usize {
        self.groups
            .partition_point(|g| g.first <= at)
            .saturating_sub(1)
    }
    pub fn id(&self, app: &App, dir: Direction, n: usize) -> String {
        format!(
            "bucket-{}-{}-{}-{n}",
            app.epoch,
            app.groups.generation,
            dir.slot()
        )
    }
    pub fn tip(&self, app: &App, n: usize) -> String {
        let b = &self.groups[n];
        let verb = if b.open {
            app.lang.text("Collapse", "收起")
        } else {
            app.lang.text("Expand", "展开")
        };
        localized!(
            app.lang,
            "{verb} {} · {} direct · {} call sites",
            "{verb} {} · 直连 {} · {} 处调用",
            b.name,
            b.count,
            b.sites
        )
    }
}
fn prefix<'a>(name: &'a str, custom: &'a str) -> Option<&'a str> {
    let rules = custom
        .split([',', '，', ';', ' ', '\n'])
        .filter(|s| !s.is_empty());
    if !custom.trim().is_empty() {
        return rules
            .filter(|s| name.starts_with(s))
            .max_by_key(|s| s.len());
    }
    let name = name.trim_start_matches('_');
    name.split_once('_')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
}
impl App {
    fn group_key(&self, p: &Place) -> String {
        let mode = self.options.group_by;
        if mode == GroupBy::Prefix {
            return prefix(&p.name, &self.options.prefixes)
                .unwrap_or(self.lang.text("Other", "其他"))
                .to_owned();
        }
        let name = self
            .index
            .root
            .as_ref()
            .and_then(|r| std::path::Path::new(&p.path).strip_prefix(r).ok())
            .and_then(|p| p.to_str())
            .unwrap_or(&p.path)
            .replace('\\', "/");
        if mode == GroupBy::Directory {
            name.rsplit_once('/')
                .map(|(dir, _)| dir)
                .filter(|d| !d.is_empty())
                .unwrap_or(self.lang.text("Project root", "工程根目录"))
                .to_owned()
        } else {
            name
        }
    }
    pub(super) fn group_visible(&self, dir: Direction, p: &Place) -> bool {
        self.groups.open(dir, &self.group_key(p))
    }
    pub fn grouped(&self, dir: Direction) -> Grouped {
        if self.focus.is_some_and(|d| d != dir) {
            return Default::default();
        }
        let mut map = BTreeMap::<String, Vec<usize>>::new();
        for &i in &self.graph.roots[dir.slot()] {
            map.entry(self.group_key(&self.graph.nodes[i].hit.place))
                .or_default()
                .push(i)
        }
        let mut entries: Vec<_> = map.into_iter().collect();
        // Stable alphabetical tie-breaker from BTreeMap.
        entries.sort_by_key(|(_, ids)| std::cmp::Reverse(ids.len()));
        let mut page = Grouped::default();
        for (name, ids) in entries {
            let open = self.groups.open(dir, &name);
            let entry = Bucket {
                name,
                count: ids.len(),
                sites: ids.iter().map(|&i| self.graph.nodes[i].sites.len()).sum(),
                open,
                first: page.rows.len(),
            };
            page.rows.push(GroupRow::Header(page.groups.len()));
            page.groups.push(entry);
            if open {
                fn append(g: &Graph, ids: &[usize], rows: &mut Vec<GroupRow>) {
                    for &i in ids {
                        rows.push(GroupRow::Node(i));
                        if g.nodes[i].expanded {
                            append(g, &g.nodes[i].children, rows);
                        }
                    }
                }
                append(&self.graph, &ids, &mut page.rows)
            }
        }
        page
    }
    pub(super) fn reset_groups(&mut self, open: bool) {
        self.groups.set_all(open);
        self.offsets = [0; 2];
    }
    pub fn reveal_group(&mut self, i: usize) {
        let mut root = i;
        while let Some(parent) = self.graph.nodes[root].parent {
            root = parent;
        }
        let node = &self.graph.nodes[root];
        let name = self.group_key(&node.hit.place);
        if !self.groups.open(node.dir, &name) {
            self.groups.generation = self.groups.generation.wrapping_add(1);
            let keys = &mut self.groups.exceptions[node.dir.slot()];
            if self.groups.all {
                keys.remove(&name);
            } else {
                keys.insert(name);
            }
        }
        let dir = node.dir;
        if let Some(n) = self
            .grouped(dir)
            .rows
            .iter()
            .position(|&r| r == GroupRow::Node(i))
        {
            self.offsets[dir.slot()] = n;
        }
    }
    pub(super) fn group_click(&mut self, id: &str) -> bool {
        let mode = match id {
            "graph-group-none" | "groups-exit" => GroupBy::None,
            "graph-group-dir" => GroupBy::Directory,
            "graph-group-file" => GroupBy::File,
            "graph-group-prefix" => GroupBy::Prefix,
            "groups-open" | "groups-close" if self.options.group_by != GroupBy::None => {
                self.reset_groups(id == "groups-open");
                self.render();
                return true;
            }
            _ if id.starts_with("bucket-") => {
                self.toggle_bucket(&id[7..]);
                return true;
            }
            _ => return false,
        };
        if self.options.group_by != mode {
            let branch = self.preview_branch();
            self.changed_project();
            self.options.group_by = mode;
            self.reset_groups(false);
            if let Some(i) = branch {
                crate::diagram::anchor(self, i);
            }
        }
        self.render();
        true
    }
    fn toggle_bucket(&mut self, id: &str) {
        let mut parts = id.split('-');
        let (Some(epoch), Some(generation), Some(slot), Some(n), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return;
        };
        let (Ok(epoch), Ok(generation), Ok(slot), Ok(n)) = (
            epoch.parse::<u64>(),
            generation.parse::<u64>(),
            slot.parse::<usize>(),
            n.parse::<usize>(),
        ) else {
            return;
        };
        if epoch != self.epoch
            || generation != self.groups.generation
            || slot >= 2
            || self.options.group_by == GroupBy::None
        {
            return;
        }
        let projection = self.grouped(BOTH[slot]);
        let Some(g) = projection.groups.get(n) else {
            return;
        };
        self.offsets[slot] = g.first;
        let keys = &mut self.groups.exceptions[slot];
        if !keys.remove(&g.name) {
            keys.insert(g.name.clone());
        }
        self.groups.generation = self.groups.generation.wrapping_add(1);
        self.render();
    }
}
