//! Small, selectable source excerpts. Use Winc's theme palette, including
//! its contrast correction, and leave the source and jump offsets intact.
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r###"//.*|/\*.*?(?:\*/|$)|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])'|#\w+|[\w]+|\s+|."###)
        .unwrap()
});

fn color(word: &str, tail: &str, ty: Option<&str>) -> Option<&'static str> {
    if word.starts_with(['"', '\'']) {
        return Some("ansi:green");
    }
    if word.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return Some("ansi:yellow");
    }
    if word.starts_with('#') {
        return Some("ansi:magenta");
    }
    if !word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    Some(match word {
        "extern" | "static" | "const" | "volatile" | "typedef" | "struct" | "class" | "enum"
        | "union" | "inline" | "return" | "if" | "else" | "for" | "while" | "do" | "switch"
        | "case" | "default" | "break" | "continue" | "goto" | "sizeof" | "fn" | "pub" | "let"
        | "mut" | "impl" | "use" | "match" | "auto" | "namespace" | "template" | "constexpr"
        | "using" => "ansi:magenta",
        "void" | "bool" | "char" | "short" | "unsigned" | "signed" | "long" | "int" | "float"
        | "double" | "usize" | "isize" | "str" => "ansi:cyan",
        "NULL" | "nullptr" | "true" | "false" => "ansi:yellow",
        _ if Some(word) == ty || word.ends_with("_t") => "ansi:cyan",
        _ if tail.trim_start().starts_with('(') => "ansi:blue",
        _ => return None,
    })
}

pub(super) fn spans(line: &str, name: &str, ty: Option<&str>, target: Option<usize>) -> Vec<Value> {
    linked_spans(line, name, ty, target, |_, _| None)
}

pub(super) fn linked_spans(
    line: &str,
    name: &str,
    ty: Option<&str>,
    target: Option<usize>,
    link: impl Fn(usize, usize) -> Option<(String, Option<bool>)>,
) -> Vec<Value> {
    let mut out = Vec::new();
    let name = name.rsplit('.').next().unwrap_or(name);
    for m in TOKEN.find_iter(line) {
        let word = m.as_str();
        let id = word
            .starts_with(|c: char| c.is_alphabetic() || c == '_')
            .then(|| link(m.start(), m.end()))
            .flatten();
        let mut span = if word.starts_with("//") || word.starts_with("/*") {
            json!({"text":word,"dim":true,"italic":true})
        } else if word == name {
            json!({"text":word,"fg":"ansi:blue","bold":true,"underline":target.is_some_and(|at| m.range().contains(&at))})
        } else if let Some(fg) = color(word, &line[m.end()..], ty) {
            json!({"text":word,"fg":fg})
        } else if id.is_some() {
            json!({"text":word})
        } else {
            if let Some(Value::String(previous)) = out.last_mut() {
                previous.push_str(word);
                continue;
            }
            json!(word)
        };
        if let Some((id, highlight)) = id {
            span["link"] = json!(id);
            if let Some(selected) = highlight {
                span["bg"] = json!(if selected { "#08665f" } else { "#d6eee8" });
                span["fg"] = json!(if selected { "#ffffff" } else { "#114d46" });
                if selected {
                    span["bold"] = json!(true);
                    span["underline"] = json!(true);
                }
            }
        }
        out.push(span);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_calls_on_generated_lines_underline_only_the_requested_column() {
        let source = format!("{} /*测*/\tRead(); Read();", " ".repeat(140));
        let (line, target) =
            crate::source::excerpt_with_offset(&source, source.rfind("Read").unwrap());
        let runs = spans(&line, "Read", None, Some(target));
        let matches: Vec<_> = runs
            .iter()
            .filter(|s| s.get("text").is_some_and(|t| t == "Read"))
            .map(|s| s["underline"].as_bool().unwrap())
            .collect();
        assert_eq!(matches, [false, true]);
    }

    #[test]
    fn preview_keeps_whitespace_and_only_marks_complete_identifiers() {
        let line = r#"  cfg.rpm = rpm_limit + 1; print("rpm"); // 转速 rpm"#;
        let spans = spans(line, "Motor.rpm", None, line.find("rpm"));
        let flat: String = spans
            .iter()
            .map(|s| s.as_str().or_else(|| s["text"].as_str()).unwrap())
            .collect();
        assert_eq!(line, flat);
        let active: Vec<_> = spans
            .iter()
            .filter(|s| s.get("underline") == Some(&Value::Bool(true)))
            .collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["text"], "rpm");
        assert_eq!(spans.last().unwrap()["dim"], true);
    }
}
