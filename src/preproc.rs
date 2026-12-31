//! Bounded, local C preprocessor previews. Never run a toolchain or project code.
mod branches;
mod expand;
use crate::index::Index;
use crate::source::{Doc, Docs, Place, by_path, same_path};
pub use branches::{Branches, State, flags};
pub(crate) use expand::Expansion;
pub use expand::Inspector;
pub(crate) use expand::{MacroEnv, called_names, expand_call};
use std::collections::{HashMap, HashSet};

pub fn ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

// Splice continued directives first. Preserve quoted text while ignoring comments.
pub(crate) fn clean(text: &str, block: &mut bool) -> String {
    let mut it = text.chars().peekable();
    let mut quote = None;
    let mut out = String::new();
    while let Some(c) = it.next() {
        if *block {
            if c == '*' && it.next_if_eq(&'/').is_some() {
                *block = false;
            }
        } else if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                out.extend(it.next());
            } else if q == c {
                quote = None;
            }
        } else if c == '/' && it.next_if_eq(&'/').is_some() {
            break;
        } else if c == '/' && it.next_if_eq(&'*').is_some() {
            *block = true;
            out.push(' ');
        } else {
            if matches!(c, '\'' | '"') {
                quote = Some(c);
            }
            out.push(c);
        }
    }
    out
}
pub(crate) fn directive(s: &str) -> (&str, &str) {
    let Some(rest) = s.trim_start().strip_prefix('#') else {
        return ("", "");
    };
    let rest = rest.trim_start();
    let i = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    (&rest[..i], rest[i..].trim_start())
}

fn tokens(s: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut s = s.trim_start();
    while let Some(c) = s.chars().next() {
        if out.len() >= 2048 {
            return None;
        }
        let n = if c == '\'' || c == '"' {
            let mut it = s.char_indices().skip(1);
            loop {
                let (i, ch) = it.next()?;
                if ch == c {
                    break i + 1;
                }
                if ch == '\\' {
                    it.next()?;
                }
            }
        } else if c.is_alphanumeric() || c == '_' {
            s.find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(s.len())
        } else if s.starts_with("...") {
            3
        } else if [
            "##", "||", "&&", "<<", ">>", "<=", ">=", "==", "!=", "++", "--", "->", "::",
        ]
        .iter()
        .any(|op| s.starts_with(op))
        {
            2
        } else {
            c.len_utf8()
        };
        out.push(s[..n].to_owned());
        s = s[n..].trim_start();
    }
    Some(out)
}
