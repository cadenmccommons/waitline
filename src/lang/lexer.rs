//! Hand-written lexer. Newlines are tokens; comments and blanks are dropped.
use super::{Diagnostic, Severity};

#[derive(Debug, Clone, PartialEq)]
pub enum T {
    Num(f64),
    /// A percent literal; holds N for `N%` (the parser divides by 100).
    Pct(f64),
    Id(String),
    P(&'static str),
    Nl,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Tok {
    pub t: T,
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

fn is_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}
fn is_cont(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// After `N%`, true when the `%` is a percent sign: unless the next token is a number, a name
/// (other than `and`/`or`) or `(`, which would be the operand of a remainder. `-` and `+` mean percent.
fn pct_follows(cs: &[char], mut k: usize) -> bool {
    while matches!(cs.get(k), Some(' ' | '\t' | '\r')) {
        k += 1;
    }
    match cs.get(k) {
        None => true,
        Some(&c) if c.is_ascii_digit() || c == '.' || c == '(' => false,
        Some(&c) if is_start(c) => {
            let mut e = k;
            while cs.get(e).is_some_and(|&c| is_cont(c)) {
                e += 1;
            }
            let w: String = cs[k..e].iter().collect();
            w == "and" || w == "or"
        }
        Some(_) => true,
    }
}

pub fn lex(src: &str, diags: &mut Vec<Diagnostic>) -> Vec<Tok> {
    let cs: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    while i < cs.len() {
        let c = cs[i];
        if c == '\n' {
            out.push(Tok {
                t: T::Nl,
                line,
                col,
                len: 1,
            });
            i += 1;
            line = line.saturating_add(1);
            col = 1;
            continue;
        }
        if c == '#' {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        let s = i;
        let t;
        if c.is_ascii_digit() {
            while cs.get(i).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
            }
            if cs.get(i) == Some(&'.') && cs.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
                while cs.get(i).is_some_and(|c| c.is_ascii_digit()) {
                    i += 1;
                }
            }
            if matches!(cs.get(i), Some('e' | 'E')) {
                let mut j = i + 1;
                if matches!(cs.get(j), Some('+' | '-')) {
                    j += 1;
                }
                if cs.get(j).is_some_and(|c| c.is_ascii_digit()) {
                    i = j;
                    while cs.get(i).is_some_and(|c| c.is_ascii_digit()) {
                        i += 1;
                    }
                }
            }
            let text: String = cs[s..i].iter().collect();
            let mut n = text.parse::<f64>().unwrap_or(f64::INFINITY);
            if !n.is_finite() {
                if diags.len() < 1000 {
                    diags.push(Diagnostic {
                        severity: Severity::Error,
                        code: "E002",
                        message: format!("number `{text}` is too large"),
                        line,
                        col,
                        len: (i - s) as u32,
                        help: None,
                        located: true,
                    });
                }
                n = 0.0;
            }
            if cs.get(i) == Some(&'%') && pct_follows(&cs, i + 1) {
                i += 1;
                t = T::Pct(n);
            } else {
                t = T::Num(n);
            }
        } else if is_start(c) {
            while cs.get(i).is_some_and(|&c| is_cont(c)) {
                i += 1;
            }
            t = T::Id(cs[s..i].iter().collect());
        } else {
            let two = cs.get(i + 1).copied();
            let (p, n): (&'static str, usize) = match (c, two) {
                ('<', Some('=')) => ("<=", 2),
                ('>', Some('=')) => (">=", 2),
                ('=', Some('=')) => ("==", 2),
                ('!', Some('=')) => ("!=", 2),
                ('(', _) => ("(", 1),
                (')', _) => (")", 1),
                ('{', _) => ("{", 1),
                ('}', _) => ("}", 1),
                (',', _) => (",", 1),
                (':', _) => (":", 1),
                (';', _) => (";", 1),
                ('+', _) => ("+", 1),
                ('-', _) => ("-", 1),
                ('*', _) => ("*", 1),
                ('/', _) => ("/", 1),
                ('%', _) => ("%", 1),
                ('<', _) => ("<", 1),
                ('>', _) => (">", 1),
                ('=', _) => ("=", 1),
                _ => {
                    if diags.len() < 1000 {
                        diags.push(Diagnostic {
                            severity: Severity::Error,
                            code: "E001",
                            message: format!("unexpected character `{c}`"),
                            line,
                            col,
                            len: 1,
                            help: (c == '!').then(|| "did you mean `!=`?".to_string()),
                            located: true,
                        });
                    }
                    i += 1;
                    col += 1;
                    continue;
                }
            };
            i += n;
            t = T::P(p);
        }
        let len = (i - s) as u32;
        out.push(Tok { t, line, col, len });
        col = col.saturating_add(len);
    }
    out.push(Tok {
        t: T::Eof,
        line,
        col,
        len: 1,
    });
    out
}
