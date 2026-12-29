use super::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    On,
    Off,
    Unknown,
}
impl State {
    fn and(self, b: Self) -> Self {
        match (self, b) {
            (Self::Off, _) | (_, Self::Off) => Self::Off,
            (Self::On, Self::On) => Self::On,
            _ => Self::Unknown,
        }
    }
    fn not(self) -> Self {
        match self {
            Self::On => Self::Off,
            Self::Off => Self::On,
            Self::Unknown => Self::Unknown,
        }
    }
    fn test(v: Option<i64>) -> Self {
        match v {
            None => Self::Unknown,
            Some(0) => Self::Off,
            _ => Self::On,
        }
    }
}

// Absent symbols are unknown: a header, toolchain or build flag could supply them.
// None means explicitly undefined. An empty string means defined without a value.
type Env = HashMap<String, Option<String>>;
pub fn flags(input: &str) -> Option<Env> {
    if input.len() > 4096 {
        return None;
    }
    let mut env = Env::new();
    for item in input
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '；'))
        .filter(|w| !w.is_empty())
    {
        let (name, val) = if let Some(name) = item.strip_prefix("-U") {
            (name, None)
        } else {
            let item = item.strip_prefix("-D").unwrap_or(item);
            let (name, value) = item.split_once('=').unwrap_or((item, "1"));
            if number(value).is_none() && !ident(value) {
                return None;
            }
            (name, Some(value.to_owned()))
        };
        if !ident(name) {
            return None;
        }
        env.insert(name.to_owned(), val);
    }
    Some(env)
}
fn number(s: &str) -> Option<i64> {
    let raw = s.trim_end_matches(['U', 'u', 'l', 'L']);
    let neg = raw.starts_with('-');
    let v = raw.strip_prefix('-').unwrap_or(raw);
    let n = if let Some(h) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = v.strip_prefix("0b").or_else(|| v.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()?
    } else if v.starts_with('0') && v.len() > 1 {
        i64::from_str_radix(v, 8).ok()?
    } else {
        v.parse::<i64>().ok()?
    };
    if neg { n.checked_neg() } else { Some(n) }
}
fn defined(env: &Env, name: &str) -> Option<i64> {
    env.get(name).map(|x| i64::from(x.is_some()))
}
fn precedence(op: &str) -> u8 {
    match op {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        ">" | "<" | "<=" | ">=" => 7,
        "<<" | ">>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => 0,
    }
}
fn binary(op: &str, a: Option<i64>, b: Option<i64>) -> Option<i64> {
    if op == "&&" && (a == Some(0) || b == Some(0)) {
        return Some(0);
    }
    if op == "||" && (a.is_some_and(|x| x != 0) || b.is_some_and(|x| x != 0)) {
        return Some(1);
    }
    let (a, b) = (a?, b?);
    Some(match op {
        "||" => i64::from(a != 0 || b != 0),
        "&&" => i64::from(a != 0 && b != 0),
        "|" => a | b,
        "^" => a ^ b,
        "&" => a & b,
        "==" => i64::from(a == b),
        "!=" => i64::from(a != b),
        ">" => i64::from(a > b),
        "<" => i64::from(a < b),
        "<=" => i64::from(a <= b),
        ">=" => i64::from(a >= b),
        "<<" => a.checked_shl(b.try_into().ok()?)?,
        ">>" => a.checked_shr(b.try_into().ok()?)?,
        "+" => a.checked_add(b)?,
        "-" => a.checked_sub(b)?,
        "*" => a.checked_mul(b)?,
        "/" => a.checked_div(b)?,
        "%" => a.checked_rem(b)?,
        _ => return None,
    })
}

type Next = Result<Option<i64>, ()>;
fn expr(t: &[String], i: &mut usize, min: u8, n: usize, env: &Env) -> Next {
    if n > 40 {
        return Err(());
    }
    let word = t.get(*i).ok_or(())?.as_str();
    *i += 1;
    let mut a = match word {
        "(" => {
            let v = expr(t, i, 1, n + 1, env)?;
            if t.get(*i).is_none_or(|s| s != ")") {
                return Err(());
            }
            *i += 1;
            v
        }
        "defined" => {
            let paren = t.get(*i).is_some_and(|s| s == "(");
            *i += usize::from(paren);
            let name = t.get(*i).ok_or(())?;
            if !ident(name) {
                return Err(());
            }
            *i += 1;
            if paren {
                if t.get(*i).is_none_or(|s| s != ")") {
                    return Err(());
                }
                *i += 1;
            }
            defined(env, name)
        }
        "!" | "-" | "+" | "~" => expr(t, i, 11, n + 1, env)?.and_then(|x| match word {
            "!" => Some(i64::from(x == 0)),
            "-" => x.checked_neg(),
            "~" => Some(!x),
            _ => Some(x),
        }),
        name if ident(name) => {
            let mut val = env.get(name);
            for _ in 0..16 {
                if let Some(Some(alias)) = val
                    && ident(alias)
                {
                    val = env.get(alias);
                } else {
                    break;
                }
            }
            match val {
                Some(None) => Some(0),
                Some(Some(raw)) => number(raw.trim_matches(['(', ')', ' '])),
                _ => None,
            }
        }
        _ => number(word),
    };
    while let Some(op) = t.get(*i) {
        let prec = precedence(op);
        if prec < min {
            break;
        }
        *i += 1;
        let b = expr(t, i, prec + 1, n + 1, env)?;
        a = binary(op, a, b);
    }
    Ok(a)
}

fn check(op: &str, rest: &str, env: &Env) -> State {
    if matches!(op, "ifdef" | "ifndef" | "elifdef" | "elifndef") {
        let s = State::test(defined(env, rest.trim()));
        return if op.ends_with("ndef") { s.not() } else { s };
    }
    let Some(t) = tokens(rest) else {
        return State::Unknown;
    };
    let mut i = 0;
    let Ok(v) = expr(&t, &mut i, 1, 0, env) else {
        return State::Unknown;
    };
    if i == t.len() {
        State::test(v)
    } else {
        State::Unknown
    }
}
#[derive(Default)]
pub struct Branches {
    pub lines: Vec<State>,
    pub guards: Vec<usize>,
    pub malformed: bool,
}
impl Branches {
    pub fn analyze(text: &str, options: &str) -> Self {
        let mut env = flags(options).unwrap_or_default();
        let mut state = State::On;
        let mut stack: Vec<(State, State, bool)> = vec![];
        let mut out = Self::default();
        let mut block = false;
        let mut lines = text.split('\n').peekable();
        while let Some(line_text) = lines.next() {
            let at = out.lines.len() + 1;
            let mut rows = 1;
            let mut logical = line_text.trim_end_matches('\r').to_owned();
            while logical.ends_with('\\') && lines.peek().is_some() {
                logical.pop();
                logical.push_str(lines.next().unwrap().trim_end_matches('\r'));
                rows += 1;
            }
            let code = clean(&logical, &mut block);
            let (op, rest) = directive(&code);
            let mut color = state;
            match op {
                "if" | "ifdef" | "ifndef" => {
                    out.guards.push(at);
                    let test = check(op, rest, &env);
                    stack.push((state, test.not(), false));
                    state = state.and(test);
                }
                "elif" | "elifdef" | "elifndef" | "else" => {
                    out.guards.push(at);
                    if let Some((parent, remaining, seen_else)) = stack.last_mut()
                        && !*seen_else
                    {
                        color = *parent;
                        *seen_else = op == "else";
                        let test = if *seen_else {
                            State::On
                        } else {
                            check(op, rest, &env)
                        };
                        state = parent.and(*remaining).and(test);
                        *remaining = remaining.and(test.not());
                    } else {
                        out.malformed = true;
                    }
                }
                "endif" => {
                    if let Some((parent, _, _)) = stack.pop() {
                        state = parent;
                        color = parent;
                    } else {
                        out.malformed = true;
                    }
                }
                "define" | "undef" if state != State::Off => {
                    let end = rest
                        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .unwrap_or(rest.len());
                    let (name, value) = rest.split_at(end);
                    if ident(name) {
                        if state == State::Unknown {
                            env.remove(name);
                        } else {
                            let value = if op == "undef" {
                                None
                            } else if value.starts_with('(') {
                                Some(String::new())
                            } else {
                                Some(value.trim().to_owned())
                            };
                            env.insert(name.into(), value);
                        }
                    }
                }
                _ => (),
            }
            out.lines.extend(std::iter::repeat_n(color, rows));
        }
        if out.malformed || !stack.is_empty() {
            out.malformed = true;
            out.lines.fill(State::Unknown);
        }
        out
    }

    pub fn nearest(&self, line: usize) -> usize {
        let i = self.guards.partition_point(|&n| n <= line);
        self.guards
            .get(i.saturating_sub(1))
            .copied()
            .unwrap_or(line)
    }

    pub fn colors(&self, doc: &Doc, id: u64) -> Value {
        let mut data = vec![];
        for (i, state) in self.lines.iter().enumerate() {
            if *state == State::Off
                && let n = doc.line(i + 1).chars().count()
                && n > 0
            {
                data.extend([i + 1, 1, n, 0]);
                if data.len() / 4 >= crate::source::MAX_HIGHLIGHTS {
                    break;
                }
            }
        }
        json!({"document":id,"revision":doc.revision,"kinds":["comment"],"data":data})
    }
}
