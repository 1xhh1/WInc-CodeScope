//! Static C/C++ value relationships. Each row is backed by a syntax node;
//! no inference of alias writes, control-flow feasibility or dynamic dispatch.
use super::*;
pub struct Options {
    pub flags: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Symbol,
    Argument(usize),
    Return,
}
#[derive(Debug)]
pub struct Edge {
    pub detail: String,
    pub next: Option<(Place, Step)>,
}
fn label(d: &Doc, n: Node) -> String {
    let text = &d.text[n.byte_range()];
    let mut s = text
        .chars()
        .take(128)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().nth(128).is_some() {
        s.push('…');
    }
    s
}
fn plain(mut n: Node) -> Option<Node> {
    for _ in 0..16 {
        n = match n.kind() {
            "identifier" | "field_identifier" => return Some(n),
            "field_expression" => n.child_by_field_name("field")?,
            "parenthesized_expression" | "reference_declarator" => n.named_child(0)?,
            "pointer_declarator" | "array_declarator" => n.child_by_field_name("declarator")?,
            "cast_expression" => n.child_by_field_name("value")?,
            _ => return None,
        }
    }
    None
}
fn endpoint(d: &Doc, n: Node) -> Option<(Place, Step)> {
    if n.kind() == "call_expression" {
        let f = n.child_by_field_name("function")?;
        if f.kind() == "identifier" && d.binding(&label(d, f), f.start_byte()).is_none() {
            return Some((d.place(f, true), Step::Return));
        }
        return None;
    }
    plain(n).map(|id| (d.place(id, true), Step::Symbol))
}
// A dereference anywhere inside a value expression can introduce an alias.
// Bound the work even for machine-generated expressions.
fn indirect_value(n: Node, budget: &mut usize) -> bool {
    if *budget == 0
        || matches!(
            n.kind(),
            "pointer_expression" | "subscript_expression" | "reference_expression"
        )
    {
        return true;
    }
    *budget -= 1;
    n.named_children(&mut n.walk())
        .any(|child| indirect_value(child, budget))
}
fn edge(d: &Doc, n: Node, access: Access) -> (Access, Edge) {
    (
        access,
        Edge {
            detail: label(d, n),
            next: endpoint(d, n),
        },
    )
}
pub(super) fn describe(d: &Doc, mut node: Node) -> Option<(Access, Edge)> {
    let name = label(d, node);
    let mut indirect = false;
    for _ in 0..48 {
        let parent = node.parent()?;
        let child = |s| parent.child_by_field_name(s);
        match parent.kind() {
            "field_expression" if child("field") != Some(node) => return None,
            "field_expression"
            | "parenthesized_expression"
            | "pointer_declarator"
            | "reference_declarator" => {}
            "init_declarator" | "assignment_expression" => {
                let left = child("left").or_else(|| child("declarator"))?;
                let right = child("right").or_else(|| child("value"))?;
                if node == left {
                    if indirect || indirect_value(right, &mut 128) {
                        return Some(edge(d, right, Access::Candidate));
                    }
                    let both = parent.kind() == "assignment_expression"
                        && child("operator").is_some_and(|op| label(d, op) != "=");
                    return Some(edge(
                        d,
                        right,
                        if both { Access::Both } else { Access::Write },
                    ));
                }
                if node == right {
                    return Some(edge(
                        d,
                        left,
                        if indirect || plain(left).is_none() {
                            Access::Candidate
                        } else {
                            Access::Read
                        },
                    ));
                }
                return None;
            }
            "argument_list" => {
                let f = parent.parent()?.child_by_field_name("function")?;
                let i = parent
                    .named_children(&mut parent.walk())
                    .filter(|x| !x.is_extra())
                    .position(|arg| arg == node)?;
                let known = !indirect
                    && f.kind() == "identifier"
                    && d.binding(&label(d, f), f.start_byte()).is_none();
                let next = known.then(|| (d.place(f, true), Step::Argument(i)));
                return Some((
                    if known {
                        Access::Read
                    } else {
                        Access::Candidate
                    },
                    Edge {
                        detail: format!("{}(…)  ·  #{}", label(d, f), i + 1),
                        next,
                    },
                ));
            }
            "call_expression" => return None,
            "return_statement" => {
                let mut ancestor = parent;
                while ancestor.kind() != "function_definition" {
                    if ancestor.kind() == "lambda_expression" {
                        return None;
                    }
                    ancestor = ancestor.parent()?;
                }
                let f = d
                    .functions
                    .iter()
                    .rev()
                    .find(|f| f.start <= node.start_byte() && node.end_byte() <= f.end)?;
                return Some((
                    if indirect {
                        Access::Candidate
                    } else {
                        Access::Read
                    },
                    Edge {
                        detail: format!("return · {}()", f.place.name),
                        next: None,
                    },
                ));
            }
            "update_expression" => {
                return Some((
                    if indirect {
                        Access::Candidate
                    } else {
                        Access::Both
                    },
                    Edge {
                        detail: label(d, parent),
                        next: None,
                    },
                ));
            }
            "pointer_expression" | "subscript_expression" | "reference_expression" => {
                indirect = true
            }
            "parameter_declaration" | "optional_parameter_declaration" => {
                let f = d
                    .functions
                    .iter()
                    .rev()
                    .find(|f| f.start <= node.start_byte() && node.end_byte() <= f.end)?;
                let args = parent.parent()?;
                let i = args
                    .named_children(&mut args.walk())
                    .filter(|x| !x.is_extra())
                    .position(|p| p == parent)?;
                return Some((
                    Access::Write,
                    Edge {
                        detail: format!("{}(…)  ·  #{}", f.place.name, i + 1),
                        next: None,
                    },
                ));
            }
            "if_statement" | "switch_statement" | "while_statement" | "for_statement"
            | "do_statement" | "condition_clause" => {
                let desc = parent.kind().split('_').next()?;
                return Some((
                    if indirect {
                        Access::Candidate
                    } else {
                        Access::Read
                    },
                    Edge {
                        detail: format!("{desc} (…)"),
                        next: None,
                    },
                ));
            }
            "cast_expression"
            | "binary_expression"
            | "unary_expression"
            | "conditional_expression"
            | "initializer_list"
            | "initializer_pair" => {}
            "expression_statement" if indirect => {
                return Some((
                    Access::Candidate,
                    Edge {
                        detail: name,
                        next: None,
                    },
                ));
            }
            _ => return None,
        }
        node = parent;
    }
    None
}

// Step into a named parameter or the unambiguous value of a single return.
// Multiple returns and nested lambdas must not silently pick the first branch.
pub fn follow(doc: &Doc, f: &Place, step: &Step) -> Option<Place> {
    if *step == Step::Symbol {
        return Some(f.clone());
    }
    let at = doc.offset(f.line, f.column)?;
    let tree = parse_tree(doc)?;
    let mut node = tree
        .root_node()
        .named_descendant_for_byte_range(at, at + f.name.len())?;
    if label(doc, node) != f.name {
        return None;
    }
    let mut params = None;
    while node.kind() != "function_definition" {
        if node.kind() == "function_declarator" && params.is_none() {
            params = node.child_by_field_name("parameters");
        }
        node = node.parent()?;
    }
    let dest = if let Step::Argument(i) = step {
        let args = params?;
        let param = args
            .named_children(&mut args.walk())
            .filter(|x| !x.is_extra())
            .nth(*i)?;
        plain(param.child_by_field_name("declarator")?)?
    } else {
        let mut cursor = node.child_by_field_name("body")?.walk();
        let mut found = None;
        loop {
            let n = cursor.node();
            if n.kind() == "return_statement" {
                if found.is_some() {
                    return None;
                }
                found = Some(plain(n.named_child(0)?)?);
            }
            if !matches!(n.kind(), "lambda_expression" | "function_definition")
                && cursor.goto_first_child()
            {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return found.map(|id| doc.place(id, true));
                }
            }
        }
    };
    Some(doc.place(dest, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Access::{Both, Candidate, Read, Write};

    fn doc(source: &str) -> Doc {
        let mut d = Doc::new(r"D:\repo\motor.cpp", "cpp", source.into(), 1);
        d.parse();
        d
    }

    fn scan(text: &str, needle: &str, flags: Option<&str>) -> Vec<(Access, String)> {
        let d = doc(text);
        let start = text.find(needle).unwrap();
        let line = d.line_number(start);
        let col = text[d.lines[line - 1]..start].chars().count() + 1;
        let target = Target::at(&d, line, col).unwrap();
        let mut result = Report::default();
        target.scan(
            &d,
            &mut result,
            Some(&Options {
                flags: flags.map(String::from),
            }),
        );
        result
            .rows
            .into_iter()
            .map(|r| (r.access, r.flow.unwrap().detail))
            .collect()
    }

    #[test]
    fn local_updates_and_uses_respect_shadowing() {
        let rows = scan(
            "int rpm=9; void run(){ int rpm=0; rpm+=1; rpm++; {int rpm=3; rpm=4;} if(rpm>0) send(7,rpm); int y=rpm+1; }",
            "rpm=0",
            None,
        );
        assert_eq!(
            rows.iter().map(|r| r.0).collect::<Vec<_>>(),
            [Write, Both, Both, Read, Read, Read],
            "{rows:?}"
        );
        assert_eq!(rows[0].1, "0");
        assert_eq!(rows[4].1, "send(…)  ·  #2");
        assert_eq!(rows[5].1, "y");
    }

    #[test]
    fn address_dereference_and_array_are_never_direct_sources() {
        let rows = scan(
            "int rpm; void f(int *p){rpm=*p; rpm=2+p[1]; *p=rpm; reset(&rpm); rpm=p[0];}",
            "rpm;",
            None,
        );
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|(a, _)| *a == Candidate), "{rows:?}");
    }

    #[test]
    fn cpp_fields_separate_owners_on_both_sides() {
        let rows = scan(
            "struct A{int rpm;}; struct B{int rpm;}; void f(A *a,B b){a->rpm=5; b.rpm=6; int y=a->rpm;}",
            "rpm=5",
            None,
        );
        assert_eq!(rows, [(Write, "5".into()), (Read, "y".into())]);
    }

    #[test]
    fn unknown_conditions_are_reviewable_and_linked_profiles_exclude_dead_rows() {
        let source = "int rpm;\nvoid f(){\n#if FEATURE\n rpm=5;\n#else\n rpm=8;\n#endif\n}";
        assert_eq!(
            scan(source, "rpm;", Some("FEATURE=1")),
            [(Write, "5".into())]
        );
        assert_eq!(
            scan(source, "rpm;", Some("FEATURE=0")),
            [(Write, "8".into())]
        );
        for flags in [None, Some("")] {
            assert_eq!(
                scan(source, "rpm;", flags),
                [(Candidate, "5".into()), (Candidate, "8".into())]
            );
        }
    }

    #[test]
    fn follow_only_unambiguous_return_and_named_argument() {
        let d = doc(
            "int run(int x, /* scale */ int *rpm){auto f=[](){return 123;}; return x;}\nint test(int x){if(x) return x; return x;}\nint other(int x){return x+1;}",
        );
        let run = &d
            .functions
            .iter()
            .find(|f| f.place.name == "run")
            .unwrap()
            .place;
        assert_eq!(follow(&d, run, &Step::Argument(1)).unwrap().name, "rpm");
        assert!(follow(&d, run, &Step::Argument(2)).is_none());
        assert_eq!(follow(&d, run, &Step::Return).unwrap().name, "x");
        for name in ["test", "other"] {
            let f = &d
                .functions
                .iter()
                .find(|f| f.place.name == name)
                .unwrap()
                .place;
            assert!(follow(&d, f, &Step::Return).is_none());
        }
    }

    #[test]
    fn private_variables_and_function_identifiers_are_not_cross_file_values() {
        let d = doc("static int rpm; void read(){rpm=1;}");
        let target = Target::at(&d, 1, 12).unwrap();
        assert!(!target.accepts(r"D:\repo\driver.cpp"));
        let idx = Index::default();
        assert!(
            idx.query_refs(&Docs::new(), &d, (1, 22), Some(Options { flags: None }))
                .is_none()
        );
    }
}
