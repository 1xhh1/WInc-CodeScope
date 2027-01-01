//! Conservative static candidates for C/C++ function pointers and callbacks.
//!
//! This deliberately reports candidates as uncertain. A registration call or
//! an assignment can be guarded, overwritten, or invoked through a different
//! runtime path, so the result is evidence for review rather than a guaranteed
//! edge in the call graph.
use super::*;
use crate::index::references::{Access, Job, Report, Row};
use crate::source::Place;
use regex::Regex;
use std::sync::mpsc;

const MAX_ROWS: usize = 2048;

pub(crate) fn start(index: &Index, docs: &Docs, center: Place) -> Job {
    let opened: Vec<_> = docs
        .values()
        .map(|d| (d.path.clone(), d.lang.clone(), d.text.clone()))
        .collect();
    let table = index.table.clone();
    let root = index
        .root
        .clone()
        .filter(|_| index.authorized && index.complete);
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut files = opened;
        let mut shadow = HashSet::new();
        for (path, _, _) in &files {
            shadow.insert(crate::index::key(path));
        }
        if let Some(real) = root.and_then(|r| r.canonicalize().ok()) {
            for file in &table.files {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let path = table.file_path(file).to_owned();
                if shadow.contains(&crate::index::key(&path)) {
                    continue;
                }
                if let Some(text) = crate::index::read_source(Path::new(&path), &real) {
                    files.push((
                        path,
                        crate::index::language(Path::new(table.file_path(file)))
                            .unwrap_or("c")
                            .to_owned(),
                        text,
                    ));
                }
            }
        }
        let mut parsed = Docs::new();
        let mut next_id = 1;
        for (path, lang, text) in files {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if lang == "rust" {
                continue;
            }
            let mut doc = Doc::new(&path, &lang, text, 0);
            doc.parse();
            parsed.insert(next_id, doc);
            next_id += 1;
        }
        let mut report = Report::default();
        for doc in parsed.values() {
            if cancel.load(Ordering::Relaxed) || report.rows.len() >= MAX_ROWS {
                report.partial = true;
                break;
            }
            scan_doc(&table, &parsed, doc, &mut report);
            report.examined += 1;
        }
        // Keep the currently selected function easy to find while still
        // exposing candidates from every parsed project file.
        report.rows.sort_by_key(|row| {
            let current = row.function.as_ref().is_some_and(|f| f.same(&center));
            let same_file = row
                .function
                .as_ref()
                .is_some_and(|f| same_path(&f.path, &center.path));
            (
                !current,
                !same_file,
                row.place.path.clone(),
                row.place.line,
                row.place.column,
                row.place.name.clone(),
            )
        });
        let _ = tx.send(report);
    });
    Job { stop, rx }
}

fn scan_doc(table: &catalog::Catalog, docs: &Docs, doc: &Doc, report: &mut Report) {
    let search = Search::new(table, docs);
    let registration = Regex::new(
        r"(?is)\b(?:register|callback|handler|hook|listener|subscribe|attach|bind|install)[A-Za-z0-9_]*\s*\(",
    )
    .unwrap();
    let assignment = Regex::new(
        r"(?m)(?P<lhs>(?:\(\s*\*\s*[A-Za-z_]\w*\s*\)|\.?[A-Za-z_]\w*(?:\s*(?:\.|->|::)\s*[A-Za-z_]\w*)?(?:\s*\[[^\]]+\])?))\s*=\s*&?\s*(?P<rhs>[A-Za-z_]\w*)",
    )
    .unwrap();
    let identifier = Regex::new(r"\b[A-Za-z_]\w*\b").unwrap();

    // Scan complete statements instead of individual lines. This preserves
    // the source location while allowing registration calls to wrap across
    // lines and interface tables to contain several assignments on one line.
    for opening in registration.find_iter(&doc.text) {
        if report.rows.len() >= MAX_ROWS {
            report.partial = true;
            break;
        }
        let Some((args_start, args_end)) = balanced_arguments(&doc.text, opening.end() - 1) else {
            report.partial = true;
            continue;
        };
        let args = &doc.text[args_start..args_end];
        for m in identifier.find_iter(args) {
            let name = m.as_str();
            if name.eq_ignore_ascii_case("void") {
                continue;
            }
            let offset = args_start + m.start();
            let (line, column, source, owner) = location(doc, offset);
            add_candidate(
                &search,
                doc,
                owner,
                name,
                line,
                column,
                source,
                "callback registration",
                report,
            );
        }
    }

    for caps in assignment.captures_iter(&doc.text) {
        if report.rows.len() >= MAX_ROWS {
            report.partial = true;
            break;
        }
        let Some(target) = caps.name("rhs") else {
            continue;
        };
        let offset = target.start();
        let (line, column, source, owner) = location(doc, offset);
        let lhs = caps.name("lhs").map_or("", |m| m.as_str());
        let evidence = if lhs.contains('.') || lhs.contains("->") || lhs.starts_with('.') {
            "interface table or member assignment"
        } else {
            "function pointer assignment"
        };
        add_candidate(
            &search,
            doc,
            owner,
            target.as_str(),
            line,
            column,
            source,
            evidence,
            report,
        );
    }
}

fn balanced_arguments(text: &str, opening: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(opening) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (offset, &byte) in bytes.iter().enumerate().skip(opening) {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == q {
                quote = None;
            }
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
            continue;
        }
        if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some((opening + 1, offset));
            }
        }
    }
    None
}

fn location(doc: &Doc, offset: usize) -> (usize, usize, &str, Option<Place>) {
    let line = doc.line_number(offset);
    let start = doc.lines.get(line.saturating_sub(1)).copied().unwrap_or(0);
    let source = row(&doc.text, &doc.lines, line).unwrap_or_default();
    let column = doc.text[start..offset].chars().count() + 1;
    let owner = doc
        .functions
        .iter()
        .rev()
        .find(|f| f.start <= offset && offset <= f.end)
        .map(|f| f.place.clone());
    (line, column, source, owner)
}

#[allow(clippy::too_many_arguments)]
fn add_candidate(
    search: &Search<'_>,
    doc: &Doc,
    owner: Option<Place>,
    name: &str,
    line: usize,
    column: usize,
    source: &str,
    evidence: &str,
    report: &mut Report,
) {
    let at = Place {
        path: doc.path.clone(),
        name: name.to_owned(),
        line,
        column,
    };
    let definitions = search.definitions(&at);
    if definitions.is_empty() && !looks_like_callback_name(name) {
        return;
    }
    let target = definitions.into_iter().next().unwrap_or_else(|| at.clone());
    let mut row = Row::new(target, Access::Candidate);
    row.function = owner;
    row.site = Some(at);
    row.evidence = format!("{evidence} · {}", source.trim());
    row.excerpt = source.trim().to_owned();
    if !report.rows.iter().any(|r| {
        r.place.same(&row.place)
            && r.site
                .as_ref()
                .is_some_and(|p| p.same(row.site.as_ref().unwrap()))
    }) {
        report.rows.push(row);
    }
}

fn looks_like_callback_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "callback", "handler", "hook", "listener", "notify", "event", "timer",
    ]
    .iter()
    .any(|part| name.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_registration_and_pointer_assignment_are_reported_as_candidates() {
        let path = r"D:\src\callbacks.c";
        let mut doc = Doc::new(
            path,
            "c",
            "void on_event(void) {}\nvoid configure(void) { register_callback(on_event); handler = on_event; }\n".into(),
            1,
        );
        doc.parse();
        let mut table = catalog::Catalog::default();
        table
            .insert(
                path.into(),
                doc.functions.clone(),
                doc.macros.clone(),
                doc.declarations
                    .iter()
                    .map(|d| Declaration {
                        place: d.place.clone(),
                        file_local: d.file_local,
                    })
                    .collect(),
                doc.symbols.clone(),
            )
            .unwrap();
        table.finish();
        let mut report = Report::default();
        let docs = Docs::new();
        scan_doc(&table, &docs, &doc, &mut report);
        assert_eq!(report.rows.len(), 2);
        assert!(report.rows.iter().all(|r| r.access == Access::Candidate));
        assert!(
            report
                .rows
                .iter()
                .all(|r| r.function.as_ref().is_some_and(|f| f.name == "configure"))
        );
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.evidence.contains("callback registration"))
        );
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.evidence.contains("function pointer assignment"))
        );
    }

    #[test]
    fn scans_multiline_registrations_and_interface_tables_in_other_functions() {
        let path = r"D:\src\callbacks.c";
        let text = "void on_open(void) {}\nvoid on_close(void) {}\nvoid configure(void) {\n  register_listener(\n    on_open,\n    user_context);\n}\nvoid install(void) {\n  const Ops ops = { .open = on_open, .close = on_close };\n}\n";
        let mut doc = Doc::new(path, "c", text.into(), 1);
        doc.parse();
        let mut table = catalog::Catalog::default();
        table
            .insert(
                path.into(),
                doc.functions.clone(),
                doc.macros.clone(),
                doc.declarations
                    .iter()
                    .map(|d| Declaration {
                        place: d.place.clone(),
                        file_local: d.file_local,
                    })
                    .collect(),
                doc.symbols.clone(),
            )
            .unwrap();
        table.finish();
        let docs = Docs::new();
        let mut report = Report::default();
        scan_doc(&table, &docs, &doc, &mut report);
        let names: HashSet<_> = report.rows.iter().map(|r| r.place.name.as_str()).collect();
        assert!(names.contains("on_open"));
        assert!(names.contains("on_close"));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.evidence.contains("interface table"))
        );
        assert!(report.rows.iter().any(|r| {
            r.function
                .as_ref()
                .is_some_and(|function| function.name == "install")
        }));
    }

    #[test]
    fn balanced_arguments_handles_nested_calls_and_quoted_parentheses() {
        let text = "register_callback(on_event(make_context(1)), \"x)\"); tail";
        let opening = text.find('(').unwrap();
        let (start, end) = balanced_arguments(text, opening).unwrap();
        assert_eq!(&text[start..end], "on_event(make_context(1)), \"x)\"");
    }

    #[test]
    fn project_wide_file_is_scanned_when_center_is_elsewhere() {
        let first_path = r"D:\src\main.c";
        let second_path = r"D:\src\interfaces.c";
        let mut first = Doc::new(first_path, "c", "void configure(void) {}\n".into(), 1);
        first.parse();
        let mut second = Doc::new(
            second_path,
            "c",
            "void on_open(void) {}\nvoid install(void) { register_listener(on_open); }\n".into(),
            1,
        );
        second.parse();
        let mut table = catalog::Catalog::default();
        for (path, doc) in [(first_path, &first), (second_path, &second)] {
            table
                .insert(
                    path.into(),
                    doc.functions.clone(),
                    doc.macros.clone(),
                    doc.declarations
                        .iter()
                        .map(|d| Declaration {
                            place: d.place.clone(),
                            file_local: d.file_local,
                        })
                        .collect(),
                    doc.symbols.clone(),
                )
                .unwrap();
        }
        table.finish();
        let docs = Docs::from([(1, first), (2, second)]);
        let mut report = Report::default();
        scan_doc(&table, &docs, &docs[&2], &mut report);
        assert!(report.rows.iter().any(|row| row.place.name == "on_open"));
    }
}
