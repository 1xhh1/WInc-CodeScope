//! Extra outline symbols collected during the existing syntax walk. Only the
//! active editor needs lexical ranges. Project data never contains local names.
use crate::source::{Doc, Place, has_static, prototype};
use tree_sitter::Node;

#[derive(
    Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Kind {
    Function,
    Declaration,
    Macro,
    Type,
    Variable,
    Constant,
    File,
}

impl Kind {
    pub fn preview(self, name: &str) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Declaration => "declaration",
            Self::Type => "type",
            Self::Constant => "constant",
            Self::Macro => "macro",
            Self::Variable if name.contains('.') => "member",
            Self::Variable => "variable",
            Self::File => "file",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Extra {
    pub place: Place,
    pub kind: Kind,
    pub file_local: bool,
    pub ty: Option<String>,
}

#[derive(Debug)]
pub struct Local {
    pub symbol: Extra,
    pub scope: std::ops::Range<usize>,
}

fn local_end(mut node: Node) -> Option<usize> {
    for _ in 0..96 {
        node = node.parent()?;
        match node.kind() {
            "compound_statement"
            | "block"
            | "function_definition"
            | "function_item"
            | "for_statement"
            | "for_range_loop"
            | "if_statement"
            | "while_statement" => return Some(node.end_byte()),
            "declaration" | "field_declaration" => return None,
            _ => {}
        }
    }
    None
}

fn declarator(mut n: Node) -> Option<Node> {
    for _ in 0..32 {
        match n.kind() {
            "identifier" | "type_identifier" | "field_identifier" => return Some(n),
            "function_declarator" if prototype(n).is_some() => return None,
            "parenthesized_declarator" | "reference_declarator" => n = n.named_child(0)?,
            "qualified_identifier" => n = n.child_by_field_name("name")?,
            _ => n = n.child_by_field_name("declarator")?,
        }
    }
    None
}

fn field_owner_key(d: &Doc, owner: Node) -> Option<String> {
    let name = owner
        .child_by_field_name("name")
        .or_else(|| owner.parent()?.child_by_field_name("declarator"))?;
    let current = d.text.get(name.byte_range())?.to_owned();
    if owner.child_by_field_name("name").is_some() {
        return Some(current);
    }
    let parent = owner.parent()?;
    if !matches!(
        parent.kind(),
        "field_declaration" | "declaration" | "type_definition"
    ) {
        return Some(current);
    }
    let mut ancestor = parent.parent();
    while let Some(node) = ancestor {
        if matches!(
            node.kind(),
            "struct_specifier" | "class_specifier" | "union_specifier"
        ) && node.child_by_field_name("body").is_some()
        {
            if let Some(outer) = field_owner_key(d, node) {
                return Some(format!("{outer}.{current}"));
            }
            break;
        }
        ancestor = node.parent();
    }
    Some(current)
}

fn type_name<'a>(d: &'a Doc, node: Node) -> Option<&'a str> {
    let mut ty = node.child_by_field_name("type")?;
    for _ in 0..12 {
        match ty.kind() {
            "type_identifier" | "primitive_type" | "sized_type_specifier"
                if (1..=160).contains(&ty.byte_range().len()) =>
            {
                return d
                    .text
                    .get(ty.byte_range())
                    .filter(|s| !s.contains(['\n', '\r', '\0']));
            }
            _ => {
                ty = ty
                    .child_by_field_name("name")
                    .or_else(|| ty.child_by_field_name("type"))?
            }
        }
    }
    None
}

pub fn collect(d: &mut Doc, node: Node, editor: bool, inside: bool, masked: Option<&[u8]>) {
    let parsed = masked.unwrap_or(d.text.as_bytes());
    let kind = node.kind();
    let rust = d.lang == "rust";
    if inside && !editor {
        return;
    }
    let mut outputs = Vec::new();
    let mut add = |name: Node, k: Kind, local: bool, private: bool| {
        if name.is_missing() || !(1..=1024).contains(&name.byte_range().len()) {
            return;
        }
        let mut place = d.place(name, editor);
        if node.kind() == "field_declaration" {
            let Some(owner) = node.parent().and_then(|n| n.parent()) else {
                return;
            };
            let Some(ty) = field_owner_key(d, owner) else {
                return;
            };
            place.name = format!("{ty}.{}", place.name);
        }
        let ty = if matches!(k, Kind::Variable | Kind::Constant) {
            type_name(d, node).map(str::to_owned)
        } else {
            None
        };
        let symbol = Extra {
            place,
            kind: k,
            file_local: private,
            ty,
        };
        if local {
            if let Some(end) = local_end(node) {
                outputs.push((symbol, Some(name.start_byte()..end)));
            }
        } else {
            outputs.push((symbol, None));
        }
    };
    match kind {
        "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier"
            if node.child_by_field_name("body").is_some() =>
        {
            if let Some(name) = node.child_by_field_name("name") {
                // A typedef with an identical tag and alias describes one type.
                // Keep the alias as its single search and preview target.
                let same_alias = node.parent().is_some_and(|parent| {
                    parent.kind() == "type_definition"
                        && parent
                            .children_by_field_name("declarator", &mut parent.walk())
                            .any(|alias| {
                                alias.kind() == "type_identifier"
                                    && parsed.get(alias.byte_range())
                                        == parsed.get(name.byte_range())
                            })
                });
                if !same_alias {
                    add(name, Kind::Type, inside, false);
                }
            }
        }
        "type_definition"
        | "declaration"
        | "field_declaration"
        | "parameter_declaration"
        | "optional_parameter_declaration"
            if !rust =>
        {
            let parameter = kind.ends_with("parameter_declaration");
            if parameter && !inside {
                return;
            }
            let private = !inside && has_static(node, parsed);
            let constant = node.children(&mut node.walk()).any(|n| {
                n.kind() == "type_qualifier" && parsed.get(n.byte_range()) == Some(b"const")
            });
            let k = if kind == "type_definition" {
                Kind::Type
            } else if constant {
                Kind::Constant
            } else {
                Kind::Variable
            };
            for decl in node.children_by_field_name("declarator", &mut node.walk()) {
                if let Some(name) = declarator(decl) {
                    add(name, k, inside, private);
                }
            }
        }
        "alias_declaration" | "struct_item" | "enum_item" | "union_item" | "trait_item"
        | "type_item" | "static_item" | "const_item" | "enumerator" | "enum_variant"
        | "macro_definition" => {
            let k = match kind {
                "static_item" => Kind::Variable,
                "const_item" | "enumerator" | "enum_variant" => Kind::Constant,
                "macro_definition" => Kind::Macro,
                _ => Kind::Type,
            };
            if let Some(name) = node.child_by_field_name("name") {
                add(name, k, inside, false);
            }
        }
        "let_declaration" | "parameter" if rust && inside => {
            if let Some(name) = node
                .child_by_field_name("pattern")
                .filter(|n| n.kind() == "identifier")
            {
                add(name, Kind::Variable, true, false);
            }
        }
        _ => {}
    }
    for (symbol, scope) in outputs {
        if let Some(scope) = scope {
            d.locals.push(Local { symbol, scope });
        } else {
            d.symbols.push(symbol);
        }
    }
}
