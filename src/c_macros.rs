//! Normalize declaration macros only in the parser input. All locations,
//! identifiers, highlights and previews still refer to the original buffer.
use crate::source::FunctionRole;
use tree_sitter::Node;

fn type_wrapper(s: &str) -> bool {
    matches!(
        s,
        "FUNC"
            | "FUNC_P2VAR"
            | "FUNC_P2CONST"
            | "P2VAR"
            | "P2CONST"
            | "CONSTP2VAR"
            | "CONSTP2CONST"
            | "VAR"
            | "CONST"
    )
}

fn defines_function(s: &str) -> bool {
    matches!(s, "TASK" | "ISR" | "ALARMCALLBACK")
}

fn upper_macro(s: &str) -> bool {
    let mut any = false;
    for b in s.bytes() {
        if b.is_ascii_uppercase() {
            any = true;
        } else if !(b.is_ascii_digit() || b == b'_') {
            return false;
        }
    }
    any
}

fn reserved_type(s: &str) -> bool {
    matches!(
        s,
        "auto"
            | "bool"
            | "char"
            | "class"
            | "const"
            | "constexpr"
            | "double"
            | "enum"
            | "extern"
            | "float"
            | "inline"
            | "int"
            | "long"
            | "namespace"
            | "register"
            | "short"
            | "signed"
            | "static"
            | "struct"
            | "template"
            | "typedef"
            | "typename"
            | "union"
            | "unsigned"
            | "using"
            | "void"
            | "volatile"
            | "wchar_t"
            | "_Bool"
            | "return"
            | "if"
            | "else"
            | "for"
            | "while"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "goto"
            | "sizeof"
            | "alignof"
            | "decltype"
            | "new"
            | "delete"
            | "operator"
            | "virtual"
            | "explicit"
            | "friend"
            | "mutable"
            | "override"
            | "final"
            | "noexcept"
            | "throw"
            | "try"
            | "catch"
    )
}

pub fn is_wrapper(s: &str) -> bool {
    type_wrapper(s) || defines_function(s)
}

fn ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 128
}

// Skip complete tokens, including directives continued with a backslash.
fn skip(src: &[u8], i: usize) -> Option<usize> {
    let tail = &src[i..];
    if tail.starts_with(b"/*") {
        return Some(
            tail[2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(src.len(), |n| i + n + 4),
        );
    }
    if tail.starts_with(b"//") || src[i] == b'#' {
        for (j, c) in tail.iter().enumerate() {
            if *c == b'\n' && !tail[..j].ends_with(b"\\") && !tail[..j].ends_with(b"\\\r") {
                return Some(i + j + 1);
            }
        }
        return Some(src.len());
    }
    if matches!(src[i], b'\'' | b'"') {
        let mut j = i + 1;
        while j < src.len() {
            if src[j] == src[i] {
                return Some(j + 1);
            }
            j += if src[j] == b'\\' { 2 } else { 1 };
        }
        return Some(src.len());
    }
    None
}

fn trivia(src: &[u8], mut i: usize) -> usize {
    while i < src.len() {
        if src[i].is_ascii_whitespace() {
            i += 1;
        } else if src[i] == b'/'
            && let Some(end) = skip(src, i)
        {
            i = end;
        } else {
            break;
        }
    }
    i
}

fn after_args(src: &[u8], mut i: usize) -> Option<usize> {
    if src.get(i) != Some(&b'(') {
        return None;
    }
    let mut level = 0;
    while i < src.len() {
        if let Some(end) = skip(src, i) {
            i = end;
            continue;
        }
        match src[i] {
            b'(' => level += 1,
            b')' => {
                level -= 1;
                if level == 0 {
                    return Some(i + 1);
                }
            }
            b';' | b'{' | b'}' => return None,
            _ => (),
        }
        i += 1;
    }
    None
}

fn extern_c_block(src: &[u8], open: usize) -> bool {
    let mut j = open;
    while j > 0 && src[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 || src[j - 1] != b'"' {
        return false;
    }
    // Walk back over the string literal and check for `extern` before it.
    let close = j - 1;
    j = close;
    loop {
        if j == 0 {
            return false;
        }
        j -= 1;
        if src[j] == b'"' && (j == 0 || src[j - 1] != b'\\') {
            break;
        }
    }
    let mut k = j;
    while k > 0 && src[k - 1].is_ascii_whitespace() {
        k -= 1;
    }
    let end = k;
    while k > 0 && ident(src[k - 1]) {
        k -= 1;
    }
    &src[k..end] == b"extern"
}

pub fn mask(text: &str) -> Option<Vec<u8>> {
    let src = text.as_bytes();
    let mut result = None;
    let mut i = 0;
    let mut braces = 0usize;
    let mut transparent = Vec::new();
    while i < src.len() {
        if let Some(end) = skip(src, i) {
            i = end;
            continue;
        }
        if src[i] == b'{' {
            let transparent_block = extern_c_block(src, i);
            transparent.push(transparent_block);
            if !transparent_block {
                braces += 1;
            }
            i += 1;
            continue;
        }
        if src[i] == b'}' {
            if transparent.pop() != Some(true) {
                braces = braces.saturating_sub(1);
            }
            i += 1;
            continue;
        }
        if !ident(src[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < src.len() && ident(src[i]) {
            i += 1;
        }
        let word = &text[start..i];
        if matches!(word, "STATIC" | "LOCAL_INLINE" | "STATIC_INLINE") {
            let next = trivia(src, i);
            if src.get(next).is_some_and(|c| ident(*c)) {
                let bytes = result.get_or_insert_with(|| src.to_vec());
                bytes[start..i].fill(b' ');
                bytes[start..start + 6].copy_from_slice(b"static");
            }
        }
        let known = type_wrapper(word);
        if !known && !(braces == 0 && upper_macro(word)) {
            continue;
        }
        let Some(end) = after_args(src, trivia(src, i)) else {
            continue;
        };
        let next = trivia(src, end);
        if !src
            .get(next)
            .is_some_and(|&c| ident(c) || c == b'*' || c == b'&')
        {
            continue;
        }
        if !known && !declares_function(src, next) {
            continue;
        }
        let bytes = result.get_or_insert_with(|| src.to_vec());
        for c in &mut bytes[start..end] {
            if !matches!(*c, b'\r' | b'\n') {
                *c = b' ';
            }
        }
        bytes[start..start + 3].copy_from_slice(b"int");
        i = end;
    }
    result
}

// A custom declaration macro is only masked when it stands before a function
// declarator at file scope. This keeps ordinary macro calls in function bodies
// and attribute wrappers on variables untouched.
fn declares_function(src: &[u8], mut i: usize) -> bool {
    loop {
        i = trivia(src, i);
        match src.get(i) {
            Some(b'*' | b'&') => i += 1,
            _ => break,
        }
    }
    if !src.get(i).is_some_and(|c| ident(*c)) {
        return false;
    }
    let start = i;
    while i < src.len() && ident(src[i]) {
        i += 1;
    }
    if std::str::from_utf8(&src[start..i]).is_ok_and(reserved_type) {
        return false;
    }
    src.get(trivia(src, i)) == Some(&b'(')
}

pub fn function_role(text: &str, start: usize, name_start: usize) -> FunctionRole {
    let Some(prefix) = text.get(start..name_start) else {
        return FunctionRole::Normal;
    };
    let mut role = FunctionRole::Normal;
    for word in prefix.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if word.is_empty() {
            continue;
        }
        let next = match word {
            "TASK" => FunctionRole::Task,
            "ISR" => FunctionRole::Isr,
            "ALARMCALLBACK" => FunctionRole::Alarm,
            _ if word.contains("RUNNABLE") => FunctionRole::Runnable,
            _ => continue,
        };
        if role == FunctionRole::Normal {
            role = next;
        }
    }
    role
}

pub fn definition_name<'a>(node: Node<'a>, name: Node<'a>, text: &str) -> Option<Node<'a>> {
    let word = &text[name.byte_range()];
    if type_wrapper(word) {
        return None;
    }
    // Accept uppercase function wrappers only in definition position. A typed
    // function or ordinary call with the same prefix keeps its real name.
    let wrapper = name.start_byte() == node.start_byte() && upper_macro(word);
    if !defines_function(word) && !wrapper {
        return Some(name);
    }
    // The C grammar normally returns the inner declarator directly. C++
    // parses CREATE_CALLBACK(name) as a function with one unnamed parameter.
    let params = node
        .child_by_field_name("declarator")?
        .child_by_field_name("parameters")?;
    let mut cursor = params.walk();
    let mut args = params
        .named_children(&mut cursor)
        .filter(|n| n.kind() != "comment");
    let arg = args.next()?;
    let id = arg.child_by_field_name("type").unwrap_or(arg);
    (args.next().is_none()
        && matches!(id.kind(), "identifier" | "type_identifier")
        && id.byte_range() == arg.byte_range())
    .then_some(id)
}
