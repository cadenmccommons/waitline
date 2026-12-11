//! The waitline language front end: source text -> `ir::Model`.
use std::fmt::Write;

mod lexer;
mod lower;
mod parser;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Stable short code, e.g. "E012", "W003".
    pub code: &'static str,
    pub message: String,
    /// 1-based.
    pub line: u32,
    /// 1-based, in characters.
    pub col: u32,
    /// Length of the underlined span, >= 1.
    pub len: u32,
    pub help: Option<String>,
    /// False for a diagnostic about a command-line override: it has no place in the source and
    /// is rendered without a snippet (`line` and `col` are then 1).
    pub located: bool,
}

/// Ok: the model plus warnings. Err: every diagnostic found (at least one Error), in source order.
pub fn compile(
    src: &str,
    overrides: &[(String, f64)],
) -> Result<(crate::ir::Model, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let toks = lexer::lex(src, &mut diags);
    let mut p = parser::Parser::new(toks, diags);
    let tops = p.program();
    let (mut diags, sites) = p.finish();
    if diags.iter().any(|d| d.severity == Severity::Error) {
        diags.sort_by_key(|d| (d.line, d.col));
        return Err(diags);
    }
    lower::lower(&tops, sites, overrides, diags)
}

/// rustc-style rendering with the source line and a caret underline, one block per diagnostic.
pub fn render(diags: &[Diagnostic], src: &str, filename: &str) -> String {
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = String::new();
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let sev = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        if !d.located {
            let help = d.help.as_ref().map_or(String::new(), |h| format!(" ({h})"));
            let _ = writeln!(out, "{sev}[{}]: {}{help}", d.code, d.message);
            continue;
        }
        let pad = " ".repeat(d.line.to_string().len());
        let text = lines
            .get((d.line as usize).wrapping_sub(1))
            .map_or("", |l| l.trim_end_matches('\r'));
        let skip = d.col.saturating_sub(1) as usize;
        let before: String = text
            .chars()
            .take(skip)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let avail = text.chars().count().saturating_sub(skip).max(1);
        let carets = "^".repeat((d.len.max(1) as usize).min(avail));
        let help = d.help.as_ref().map_or(String::new(), |h| format!(" {h}"));
        let _ = write!(
            out,
            "{sev}[{}]: {}\n{pad}--> {filename}:{}:{}\n{pad} |\n{} | {text}\n{pad} | {before}{carets}{help}\n",
            d.code, d.message, d.line, d.col, d.line
        );
    }
    out
}

fn lev(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// "did you mean `x`?" for the closest candidate within edit distance 2.
pub(crate) fn suggest<'a>(name: &str, cands: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let a: Vec<char> = name.chars().collect();
    let mut best: Option<(usize, &str)> = None;
    for c in cands {
        let b: Vec<char> = c.chars().collect();
        if c == name || a.len().abs_diff(b.len()) > 2 {
            continue;
        }
        let d = lev(&a, &b);
        if d <= 2 && d < a.len().max(b.len()) && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| format!("did you mean `{c}`?"))
}
