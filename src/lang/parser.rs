//! Recursive-descent parser producing an AST with source spans.
use super::lexer::{T, Tok};
use super::{Diagnostic, Severity, suggest};
use crate::ir::{BinOp, TimeUnit};

pub const MAX_DEPTH: u32 = 64;

pub const KEYWORDS: &[&str] = &[
    "unit", "let", "resource", "schedule", "repeat", "lifo", "arrive", "every", "rate", "per",
    "first", "limit", "until", "process", "run", "warmup", "reps", "seed", "done", "seize",
    "delay", "release", "use", "for", "priority", "maxwait", "set", "record", "branch", "else",
    "if", "goto", "leave", "now", "age", "and", "or", "not",
];
pub const UNITS: &[&str] = &["s", "sec", "min", "h", "hr", "d", "day"];
pub const STATE_FNS: &[&str] = &["queue", "busy", "idle", "capacity", "wip"];
pub const MATH_FNS: &[&str] = &["min", "max", "abs", "floor", "ceil", "round"];
pub const DISTS: &[&str] = &[
    "exp",
    "uniform",
    "tri",
    "normal",
    "lognormal",
    "erlang",
    "gamma",
    "weibull",
    "pick",
];
const STEP_WORDS: &[&str] = &[
    "seize", "delay", "release", "use", "set", "record", "branch", "if", "goto", "leave",
];
const TOP_WORDS: &[&str] = &["unit", "let", "resource", "arrive", "process", "run"];

pub fn unit_secs(w: &str) -> Option<f64> {
    match w {
        "s" | "sec" => Some(1.0),
        "min" => Some(60.0),
        "h" | "hr" => Some(3600.0),
        "d" | "day" => Some(86400.0),
        _ => None,
    }
}

pub fn unit_of(w: &str) -> Option<TimeUnit> {
    match w {
        "s" | "sec" => Some(TimeUnit::Seconds),
        "min" => Some(TimeUnit::Minutes),
        "h" | "hr" => Some(TimeUnit::Hours),
        "d" | "day" => Some(TimeUnit::Days),
        _ => None,
    }
}

pub fn is_func(w: &str) -> bool {
    STATE_FNS.contains(&w) || MATH_FNS.contains(&w) || DISTS.contains(&w)
}

/// Why `w` cannot be a name, or None if it can.
pub fn reserved_msg(w: &str) -> Option<String> {
    if UNITS.contains(&w) {
        Some(format!("`{w}` is a time unit and cannot be used as a name"))
    } else if is_func(w) {
        Some(format!(
            "`{w}` is a function name and cannot be used as a name"
        ))
    } else if KEYWORDS.contains(&w) {
        Some(format!(
            "`{w}` is a reserved word and cannot be used as a name"
        ))
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sp {
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

fn join(a: Sp, b: Sp) -> Sp {
    if a.line == b.line && b.col + b.len > a.col {
        Sp {
            len: b.col + b.len - a.col,
            ..a
        }
    } else {
        a
    }
}

#[derive(Debug, Clone)]
pub struct Name {
    pub s: String,
    pub sp: Sp,
}

#[derive(Debug, Clone)]
pub struct Ex {
    pub k: ExK,
    pub sp: Sp,
    /// Nesting height, capped at MAX_DEPTH so later passes cannot recurse deeply. The left
    /// spine of binary operators does not count: later passes walk it in a loop.
    pub h: u32,
}

/// Dropping a long operator chain must not recurse once per link.
impl Drop for Ex {
    fn drop(&mut self) {
        fn left(e: &mut Ex) -> Option<Ex> {
            let sp = e.sp;
            match &mut e.k {
                ExK::Bin(_, l, _) => Some(std::mem::replace(
                    &mut **l,
                    Ex {
                        k: ExK::Now,
                        sp,
                        h: 1,
                    },
                )),
                _ => None,
            }
        }
        let mut next = left(self);
        while let Some(mut e) = next {
            next = left(&mut e);
        }
    }
}

#[derive(Debug, Clone)]
pub enum ExK {
    Num(f64),
    /// number and the length of its unit in seconds
    Dur(f64, f64),
    Name(String),
    Now,
    Age,
    Neg(Box<Ex>),
    Not(Box<Ex>),
    Bin(BinOp, Box<Ex>, Box<Ex>),
    /// `site` is u32::MAX for calls that are not distributions.
    Call {
        name: String,
        args: Vec<Ex>,
        site: u32,
    },
    Pick {
        entries: Vec<(Ex, Ex)>,
        site: u32,
    },
}

#[derive(Debug)]
pub struct Step {
    pub k: StepK,
    pub sp: Sp,
}

#[derive(Debug)]
pub struct SeizeArgs {
    pub res: Name,
    pub qty: Option<Ex>,
    pub prio: Option<Ex>,
    /// span of `maxwait`, wait expression, block
    pub maxwait: Option<(Sp, Ex, Vec<Step>)>,
}

#[derive(Debug)]
pub enum StepK {
    Seize(SeizeArgs),
    Use(SeizeArgs, Ex),
    Delay(Ex),
    Release(Name, Option<Ex>),
    Set(Name, Ex),
    Record(Name, Ex),
    Branch {
        site: u32,
        arms: Vec<(f64, Sp, Vec<Step>)>,
        els: Option<Vec<Step>>,
    },
    /// `if` and its `else if` arms (span of each `if`, condition, block), then the `else` block.
    If {
        arms: Vec<(Sp, Ex, Vec<Step>)>,
        els: Option<Vec<Step>>,
    },
    Goto(Name),
    Leave(Option<Name>),
}

#[derive(Debug)]
pub struct Entry {
    pub t: Ex,
    pub v: Ex,
    pub per: Option<f64>,
}

#[derive(Debug)]
pub struct Table {
    pub sp: Sp,
    pub entries: Vec<Entry>,
    pub repeat: Option<Ex>,
}

#[derive(Debug)]
pub enum Cap {
    Fixed(Ex),
    Sched(Table),
}

#[derive(Debug)]
pub enum ArrKind {
    Every { gap: Ex, first: Option<Ex> },
    Rate { table: Table, site: u32 },
}

#[derive(Debug)]
pub enum Top {
    Unit(TimeUnit, Sp),
    Let(Name, Ex),
    Resource {
        name: Name,
        cap: Cap,
        lifo: bool,
    },
    Arrive {
        name: Name,
        kind: ArrKind,
        limit: Option<Ex>,
        until: Option<Ex>,
        body: Vec<Step>,
    },
    Process {
        name: Name,
        body: Vec<Step>,
    },
    Run {
        sp: Sp,
        until_done: bool,
        len: Option<Ex>,
        warmup: Option<Ex>,
        reps: Option<Ex>,
        seed: Option<Ex>,
    },
}

type R<X> = Result<X, ()>;

pub struct Parser {
    toks: Vec<Tok>,
    eof: Tok,
    pos: usize,
    last: Sp,
    diags: Vec<Diagnostic>,
    sites: Vec<u32>,
    edepth: u32,
    bdepth: u32,
    /// Set when an unclosed `{` was reported; enclosing blocks then stop without further errors.
    unclosed: bool,
}

fn sp_of(t: &Tok) -> Sp {
    Sp {
        line: t.line,
        col: t.col,
        len: t.len.max(1),
    }
}

impl Parser {
    pub fn new(toks: Vec<Tok>, diags: Vec<Diagnostic>) -> Self {
        let eof = toks.last().cloned().unwrap_or(Tok {
            t: T::Eof,
            line: 1,
            col: 1,
            len: 1,
        });
        Parser {
            toks,
            eof,
            pos: 0,
            last: Sp {
                line: 1,
                col: 1,
                len: 1,
            },
            diags,
            sites: Vec::new(),
            edepth: 0,
            bdepth: 0,
            unclosed: false,
        }
    }

    pub fn finish(self) -> (Vec<Diagnostic>, Vec<u32>) {
        (self.diags, self.sites)
    }

    // ---- token helpers ----
    fn tok(&self) -> &Tok {
        self.toks.get(self.pos).unwrap_or(&self.eof)
    }
    fn tok_at(&self, k: usize) -> &Tok {
        self.toks.get(k).unwrap_or(&self.eof)
    }
    fn bump(&mut self) -> Tok {
        let t = self.tok().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        self.last = sp_of(&t);
        t
    }
    fn here(&self) -> Sp {
        sp_of(self.tok())
    }
    fn is_p(&self, s: &str) -> bool {
        matches!(&self.tok().t, T::P(p) if *p == s)
    }
    fn is_id(&self, s: &str) -> bool {
        matches!(&self.tok().t, T::Id(w) if w == s)
    }
    fn skip_nl(&mut self) {
        while matches!(self.tok().t, T::Nl) {
            self.bump();
        }
    }
    fn skip_seps(&mut self) {
        while matches!(self.tok().t, T::Nl | T::P(";")) {
            self.bump();
        }
    }
    fn describe(&self) -> String {
        match &self.tok().t {
            T::Num(_) | T::Pct(_) => "a number".into(),
            T::Id(w) => format!("`{w}`"),
            T::P(p) => format!("`{p}`"),
            T::Nl => "end of line".into(),
            T::Eof => "end of file".into(),
        }
    }

    fn err(&mut self, sp: Sp, code: &'static str, msg: String, help: Option<String>) {
        if self.diags.len() < 1000 {
            self.diags.push(Diagnostic {
                severity: Severity::Error,
                code,
                message: msg,
                line: sp.line,
                col: sp.col,
                len: sp.len.max(1),
                help,
                located: true,
            });
        }
    }
    fn syntax<X>(&mut self, expected: &str) -> R<X> {
        let msg = format!("expected {expected}, found {}", self.describe());
        let sp = self.here();
        self.err(sp, "E002", msg, None);
        Err(())
    }
    fn expect_p(&mut self, s: &'static str) -> R<Sp> {
        if self.is_p(s) {
            Ok(sp_of(&self.bump()))
        } else {
            self.syntax(&format!("`{s}`"))
        }
    }
    /// At a top-level keyword or end of file inside the block opened at `open`: report it once.
    fn at_block_end(&self) -> bool {
        matches!(self.tok().t, T::Eof)
            || matches!(&self.tok().t, T::Id(w)
                if ["unit", "let", "resource", "arrive", "process", "run"].contains(&w.as_str()))
    }
    fn unclosed<X>(&mut self, open: Sp) -> R<X> {
        let line = self.tok().line;
        self.err(
            Sp { len: 1, ..open },
            "E002",
            "this `{` is never closed".into(),
            Some(format!("add `}}` before line {line}")),
        );
        self.unclosed = true;
        Err(())
    }
    fn expect_kw(&mut self, w: &str) -> R<()> {
        if self.is_id(w) {
            self.bump();
            Ok(())
        } else {
            self.syntax(&format!("`{w}`"))
        }
    }
    fn enter(&mut self, block: bool) -> R<()> {
        let d = if block { self.bdepth } else { self.edepth };
        if d >= MAX_DEPTH {
            let sp = self.here();
            let what = if block { "blocks" } else { "expressions" };
            self.err(
                sp,
                "E003",
                format!("{what} are nested more than {MAX_DEPTH} deep"),
                None,
            );
            return Err(());
        }
        if block {
            self.bdepth += 1;
        } else {
            self.edepth += 1;
        }
        Ok(())
    }
    fn leave(&mut self, block: bool) {
        if block {
            self.bdepth = self.bdepth.saturating_sub(1);
        } else {
            self.edepth = self.edepth.saturating_sub(1);
        }
    }

    /// Skip to the end of the current statement (newline or `;` at brace depth 0) or a closing `}`.
    fn sync(&mut self) {
        let mut depth = 0i32;
        loop {
            match &self.tok().t {
                T::Eof => return,
                T::Nl | T::P(";") if depth <= 0 => return,
                T::P("}") if depth <= 0 => return,
                T::P("{") => depth += 1,
                T::P("}") => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }
    fn end_stmt(&mut self) -> R<()> {
        match &self.tok().t {
            T::Nl | T::P(";") | T::P("}") | T::Eof => Ok(()),
            _ => {
                let msg = format!("expected end of statement, found {}", self.describe());
                let sp = self.here();
                self.err(
                    sp,
                    "E002",
                    msg,
                    Some("separate statements with a newline or `;`".into()),
                );
                Err(())
            }
        }
    }

    // ---- names ----
    fn decl_name(&mut self) -> R<Name> {
        match self.tok().t.clone() {
            T::Id(w) => {
                let sp = self.here();
                if let Some(m) = reserved_msg(&w) {
                    self.bump();
                    self.err(sp, "E004", m, None);
                    return Err(());
                }
                self.bump();
                Ok(Name { s: w, sp })
            }
            _ => self.syntax("a name"),
        }
    }
    /// A name in a use position (resource, process): reserved words get the specific message.
    fn name_ref(&mut self, what: &str) -> R<Name> {
        match self.tok().t.clone() {
            T::Id(w) => {
                let sp = self.here();
                if let Some(m) = reserved_msg(&w) {
                    self.bump();
                    self.err(sp, "E004", m, None);
                    return Err(());
                }
                self.bump();
                Ok(Name { s: w, sp })
            }
            _ => self.syntax(&format!("a {what} name")),
        }
    }

    // ---- expressions ----
    pub fn expr(&mut self) -> R<Ex> {
        self.enter(false)?;
        let r = self.or_();
        self.leave(false);
        r
    }
    fn mk(&mut self, k: ExK, sp: Sp, h: u32) -> R<Ex> {
        if h > MAX_DEPTH {
            self.err(
                sp,
                "E003",
                format!("expression is nested more than {MAX_DEPTH} deep"),
                None,
            );
            return Err(());
        }
        Ok(Ex { k, sp, h })
    }
    fn bin(&mut self, op: BinOp, l: Ex, r: Ex) -> R<Ex> {
        let (sp, h) = (join(l.sp, r.sp), l.h.max(1 + r.h));
        self.mk(ExK::Bin(op, Box::new(l), Box::new(r)), sp, h)
    }
    fn or_(&mut self) -> R<Ex> {
        let mut l = self.and_()?;
        while self.is_id("or") {
            self.bump();
            let r = self.and_()?;
            l = self.bin(BinOp::Or, l, r)?;
        }
        Ok(l)
    }
    fn and_(&mut self) -> R<Ex> {
        let mut l = self.not_()?;
        while self.is_id("and") {
            self.bump();
            let r = self.not_()?;
            l = self.bin(BinOp::And, l, r)?;
        }
        Ok(l)
    }
    fn not_(&mut self) -> R<Ex> {
        if self.is_id("not") {
            let sp = sp_of(&self.bump());
            self.enter(false)?;
            let e = self.not_();
            self.leave(false);
            let e = e?;
            let (sp, h) = (join(sp, e.sp), e.h + 1);
            return self.mk(ExK::Not(Box::new(e)), sp, h);
        }
        self.cmp()
    }
    fn cmp_op(&self) -> Option<BinOp> {
        match &self.tok().t {
            T::P("<") => Some(BinOp::Lt),
            T::P("<=") => Some(BinOp::Le),
            T::P(">") => Some(BinOp::Gt),
            T::P(">=") => Some(BinOp::Ge),
            T::P("==") => Some(BinOp::Eq),
            T::P("!=") => Some(BinOp::Ne),
            _ => None,
        }
    }
    fn cmp(&mut self) -> R<Ex> {
        let l = self.add()?;
        let Some(op) = self.cmp_op() else {
            return Ok(l);
        };
        self.bump();
        let r = self.add()?;
        let e = self.bin(op, l, r)?;
        if self.cmp_op().is_some() {
            let sp = self.here();
            self.err(
                sp,
                "E002",
                "comparisons cannot be chained".into(),
                Some("combine them with `and`".into()),
            );
            return Err(());
        }
        Ok(e)
    }
    fn add(&mut self) -> R<Ex> {
        let mut l = self.mul()?;
        loop {
            let op = match &self.tok().t {
                T::P("+") => BinOp::Add,
                T::P("-") => BinOp::Sub,
                _ => return Ok(l),
            };
            self.bump();
            let r = self.mul()?;
            l = self.bin(op, l, r)?;
        }
    }
    fn mul(&mut self) -> R<Ex> {
        let mut l = self.unary()?;
        loop {
            let op = match &self.tok().t {
                T::P("*") => BinOp::Mul,
                T::P("/") => BinOp::Div,
                T::P("%") => BinOp::Rem,
                _ => return Ok(l),
            };
            self.bump();
            let r = self.unary()?;
            l = self.bin(op, l, r)?;
        }
    }
    fn unary(&mut self) -> R<Ex> {
        if self.is_p("-") {
            let sp = sp_of(&self.bump());
            self.enter(false)?;
            let e = self.unary();
            self.leave(false);
            let e = e?;
            let (sp, h) = (join(sp, e.sp), e.h + 1);
            return self.mk(ExK::Neg(Box::new(e)), sp, h);
        }
        self.primary()
    }
    fn primary(&mut self) -> R<Ex> {
        let t = self.tok().clone();
        let sp = sp_of(&t);
        match t.t {
            T::Num(n) => {
                self.bump();
                if let T::Id(w) = &self.tok().t
                    && let Some(secs) = unit_secs(w)
                {
                    let end = sp_of(&self.bump());
                    return self.mk(ExK::Dur(n, secs), join(sp, end), 1);
                }
                self.mk(ExK::Num(n), sp, 1)
            }
            T::Pct(n) => {
                self.bump();
                self.mk(ExK::Num(n / 100.0), sp, 1)
            }
            T::P("(") => {
                self.bump();
                self.skip_nl();
                let mut e = self.expr()?;
                self.skip_nl();
                let end = self.expect_p(")")?;
                e.sp = join(sp, end);
                Ok(e)
            }
            T::Id(w) => {
                if w == "now" || w == "age" {
                    self.bump();
                    let k = if w == "now" { ExK::Now } else { ExK::Age };
                    return self.mk(k, sp, 1);
                }
                if is_func(&w) {
                    if matches!(self.tok_at(self.pos + 1).t, T::P("(")) {
                        return self.call(w, sp);
                    }
                    self.bump();
                    let m = if w == "min" {
                        "`min` is a time unit after a number and a function before `(`".to_string()
                    } else {
                        format!("`{w}` is a function; write `{w}(...)`")
                    };
                    self.err(sp, "E050", m, None);
                    return Err(());
                }
                if let Some(m) = reserved_msg(&w) {
                    self.bump();
                    let (code, m) = if UNITS.contains(&w.as_str()) {
                        ("E004", m)
                    } else {
                        (
                            "E002",
                            format!("expected an expression, found reserved word `{w}`"),
                        )
                    };
                    self.err(sp, code, m, None);
                    return Err(());
                }
                self.bump();
                self.mk(ExK::Name(w), sp, 1)
            }
            _ => self.syntax("an expression"),
        }
    }
    fn call(&mut self, name: String, sp: Sp) -> R<Ex> {
        let site = if DISTS.contains(&name.as_str()) {
            self.sites.push(sp.line);
            (self.sites.len() - 1) as u32
        } else {
            u32::MAX
        };
        self.bump();
        self.bump(); // `(`
        self.skip_nl();
        let mut args = Vec::new();
        let mut entries = Vec::new();
        let is_pick = name == "pick";
        if !self.is_p(")") {
            loop {
                self.skip_nl();
                let a = self.expr()?;
                if is_pick {
                    self.skip_nl();
                    self.expect_p(":")?;
                    self.skip_nl();
                    let w = self.expr()?;
                    entries.push((a, w));
                } else {
                    args.push(a);
                }
                self.skip_nl();
                if self.is_p(",") {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        let end = self.expect_p(")")?;
        let sp = join(sp, end);
        let h = 1 + args
            .iter()
            .chain(entries.iter().flat_map(|(a, b)| [a, b]))
            .map(|e| e.h)
            .max()
            .unwrap_or(0);
        let k = if is_pick {
            ExK::Pick { entries, site }
        } else {
            ExK::Call { name, args, site }
        };
        self.mk(k, sp, h)
    }

    // ---- steps ----
    fn block(&mut self) -> R<Vec<Step>> {
        let open = self.expect_p("{")?;
        self.enter(true)?;
        let mut v = Vec::new();
        let r = loop {
            self.skip_seps();
            if self.is_p("}") {
                self.bump();
                break Ok(v);
            }
            if self.at_block_end() {
                break self.unclosed(open);
            }
            let before = self.pos;
            match self.step() {
                Ok(s) => v.push(s),
                Err(()) => {
                    if self.unclosed {
                        break Err(());
                    }
                    self.sync();
                    if self.pos == before {
                        self.bump();
                    }
                }
            }
        };
        self.leave(true);
        r
    }

    fn opt_qty(&mut self) -> R<Option<Ex>> {
        match self.tok().t.clone() {
            T::Num(_) | T::P("(") => Ok(Some(self.primary()?)),
            T::Id(w) if reserved_msg(&w).is_none() => {
                let sp = sp_of(&self.bump());
                Ok(Some(Ex {
                    k: ExK::Name(w),
                    sp,
                    h: 1,
                }))
            }
            _ => Ok(None),
        }
    }

    fn seize_args(&mut self) -> R<SeizeArgs> {
        let res = self.name_ref("resource")?;
        let qty = self.opt_qty()?;
        let (mut prio, mut maxwait) = (None, None);
        loop {
            if prio.is_none() && self.is_id("priority") {
                self.bump();
                prio = Some(self.expr()?);
            } else if maxwait.is_none() && self.is_id("maxwait") {
                let msp = sp_of(&self.bump());
                let w = self.expr()?;
                let b = self.block()?;
                maxwait = Some((msp, w, b));
            } else {
                break;
            }
        }
        Ok(SeizeArgs {
            res,
            qty,
            prio,
            maxwait,
        })
    }

    fn step(&mut self) -> R<Step> {
        let t = self.tok().clone();
        let sp = sp_of(&t);
        let T::Id(w) = &t.t else {
            return self.syntax("a step");
        };
        let k = match w.as_str() {
            "seize" => {
                self.bump();
                StepK::Seize(self.seize_args()?)
            }
            "use" => {
                self.bump();
                let a = self.seize_args()?;
                self.expect_kw("for")?;
                StepK::Use(a, self.expr()?)
            }
            "delay" => {
                self.bump();
                StepK::Delay(self.expr()?)
            }
            "release" => {
                self.bump();
                let r = self.name_ref("resource")?;
                StepK::Release(r, self.opt_qty()?)
            }
            "set" | "record" => {
                self.bump();
                let n = self.decl_name()?;
                self.expect_p("=")?;
                let e = self.expr()?;
                if w == "set" {
                    StepK::Set(n, e)
                } else {
                    StepK::Record(n, e)
                }
            }
            "goto" => {
                self.bump();
                StepK::Goto(self.name_ref("process")?)
            }
            "leave" => {
                self.bump();
                let mut label = None;
                if let T::Id(l) = self.tok().t.clone() {
                    let lsp = self.here();
                    self.bump();
                    if l != "done"
                        && let Some(m) = reserved_msg(&l)
                    {
                        self.err(lsp, "E004", m, None);
                        return Err(());
                    }
                    label = Some(Name { s: l, sp: lsp });
                }
                StepK::Leave(label)
            }
            "if" => {
                self.bump();
                self.if_rest(sp)?
            }
            "branch" => {
                self.bump();
                self.sites.push(sp.line);
                let site = (self.sites.len() - 1) as u32;
                self.branch(site)?
            }
            _ => {
                let msg = format!("expected a step, found `{w}`");
                let help = suggest(w, STEP_WORDS.iter().copied());
                self.bump();
                self.err(sp, "E002", msg, help);
                return Err(());
            }
        };
        self.end_stmt()?;
        Ok(Step { k, sp })
    }

    /// After `if`; `else if` arms are collected in a loop, so only real nesting counts.
    fn if_rest(&mut self, mut sp: Sp) -> R<StepK> {
        let mut arms = Vec::new();
        loop {
            let cond = self.expr()?;
            let then = self.block()?;
            arms.push((sp, cond, then));
            let mut k = self.pos;
            while matches!(self.tok_at(k).t, T::Nl) {
                k += 1;
            }
            if !matches!(&self.tok_at(k).t, T::Id(w) if w == "else") {
                return Ok(StepK::If { arms, els: None });
            }
            self.pos = k;
            self.bump();
            if self.is_id("if") {
                sp = sp_of(&self.bump());
            } else {
                let els = Some(self.block()?);
                return Ok(StepK::If { arms, els });
            }
        }
    }

    fn branch(&mut self, site: u32) -> R<StepK> {
        let open = self.expect_p("{")?;
        self.enter(true)?;
        let mut arms = Vec::new();
        let mut els = None;
        let r = loop {
            self.skip_seps();
            if self.at_block_end() {
                break self.unclosed(open);
            }
            match self.tok().t.clone() {
                T::P("}") => {
                    self.bump();
                    break Ok(());
                }
                T::Pct(n) if els.is_none() => {
                    let sp = sp_of(&self.bump());
                    match self.block() {
                        Ok(b) => arms.push((n, sp, b)),
                        Err(()) => break Err(()),
                    }
                }
                T::Id(w) if w == "else" && els.is_none() => {
                    self.bump();
                    match self.block() {
                        Ok(b) => els = Some(b),
                        Err(()) => break Err(()),
                    }
                }
                _ => {
                    break self.syntax(if els.is_some() {
                        "`}` (`else` must be the last arm)"
                    } else {
                        "a percentage like `25%`, `else` or `}`"
                    });
                }
            }
        };
        self.leave(true);
        if r.is_err() && self.unclosed {
            return Err(());
        }
        if r.is_err() {
            // skip to the branch's closing brace so the error does not cascade
            let mut depth = 1;
            while depth > 0 && !matches!(self.tok().t, T::Eof) {
                match self.bump().t {
                    T::P("{") => depth += 1,
                    T::P("}") => depth -= 1,
                    _ => {}
                }
            }
            return Err(());
        }
        Ok(StepK::Branch { site, arms, els })
    }

    // ---- top level ----
    pub fn program(&mut self) -> Vec<Top> {
        let mut v = Vec::new();
        loop {
            self.skip_seps();
            if matches!(self.tok().t, T::Eof) || self.diags.len() >= 1000 {
                return v; // past the diagnostic cap nothing more is collected
            }
            let before = self.pos;
            if self.is_p("}") {
                let sp = self.here();
                self.err(sp, "E002", "unexpected `}`".into(), None);
                self.bump();
                continue;
            }
            match self.top() {
                Ok(t) => v.push(t),
                Err(()) => {
                    if std::mem::take(&mut self.unclosed) {
                        continue; // resume at the keyword that interrupted the block
                    }
                    self.sync();
                    if self.pos == before {
                        self.bump();
                    }
                }
            }
        }
    }

    fn table(&mut self, rate: bool) -> R<Table> {
        let sp = self.expect_p("{")?;
        let mut entries = Vec::new();
        loop {
            while matches!(self.tok().t, T::Nl | T::P(",")) {
                self.bump();
            }
            if self.is_p("}") {
                self.bump();
                break;
            }
            if matches!(self.tok().t, T::Eof) {
                return self.syntax("`}`");
            }
            let r = (|| {
                let t = self.expr()?;
                self.expect_p(":")?;
                let v = self.expr()?;
                let mut per = None;
                if self.is_id("per") {
                    let psp = sp_of(&self.bump());
                    if !rate {
                        self.err(psp, "E002", "`per` is only for `rate` tables".into(), None);
                        return Err(());
                    }
                    match &self.tok().t {
                        T::Id(u) if unit_secs(u).is_some() => {
                            per = unit_secs(u);
                            self.bump();
                        }
                        _ => return self.syntax("a time unit after `per`"),
                    }
                }
                if !matches!(self.tok().t, T::Nl | T::P(",") | T::P("}")) {
                    return self.syntax("`,` or end of line");
                }
                Ok(Entry { t, v, per })
            })();
            match r {
                Ok(e) => entries.push(e),
                Err(()) => {
                    while !matches!(self.tok().t, T::Nl | T::P(",") | T::P("}") | T::Eof) {
                        self.bump();
                    }
                }
            }
        }
        Ok(Table {
            sp,
            entries,
            repeat: None,
        })
    }

    fn top(&mut self) -> R<Top> {
        let t = self.tok().clone();
        let sp = sp_of(&t);
        let T::Id(w) = &t.t else {
            return self.syntax("a statement");
        };
        let top = match w.as_str() {
            "unit" => {
                self.bump();
                let isp = self.here();
                match &self.tok().t {
                    T::Id(u) if unit_of(u).is_some() => {
                        let u = unit_of(u);
                        self.bump();
                        Top::Unit(u.unwrap_or(TimeUnit::Minutes), isp)
                    }
                    _ => return self.syntax("a time unit (`s`, `min`, `h` or `d`)"),
                }
            }
            "let" => {
                self.bump();
                let n = self.decl_name()?;
                self.expect_p("=")?;
                Top::Let(n, self.expr()?)
            }
            "resource" => {
                self.bump();
                let name = self.decl_name()?;
                let (mut lifo, mut repeat) = (false, None);
                let mut cap = if self.is_id("schedule") {
                    self.bump();
                    Cap::Sched(self.table(false)?)
                } else {
                    Cap::Fixed(self.expr()?)
                };
                loop {
                    if self.is_id("lifo") {
                        self.bump();
                        lifo = true;
                    } else if self.is_id("repeat")
                        && matches!(cap, Cap::Sched(_))
                        && repeat.is_none()
                    {
                        self.bump();
                        repeat = Some(self.expr()?);
                    } else {
                        break;
                    }
                }
                if let Cap::Sched(t) = &mut cap {
                    t.repeat = repeat;
                }
                Top::Resource { name, cap, lifo }
            }
            "arrive" => {
                self.bump();
                let name = self.decl_name()?;
                let (mut first, mut limit, mut until, mut repeat) = (None, None, None, None);
                let mut kind = if self.is_id("every") {
                    self.bump();
                    ArrKind::Every {
                        gap: self.expr()?,
                        first: None,
                    }
                } else if self.is_id("rate") {
                    let rsp = sp_of(&self.bump());
                    self.sites.push(rsp.line);
                    let site = (self.sites.len() - 1) as u32;
                    ArrKind::Rate {
                        table: self.table(true)?,
                        site,
                    }
                } else {
                    return self.syntax("`every` or `rate`");
                };
                while let T::Id(w) = self.tok().t.clone() {
                    let is_every = matches!(kind, ArrKind::Every { .. });
                    let wsp = self.here();
                    match w.as_str() {
                        "first" if is_every && first.is_none() => {
                            self.bump();
                            first = Some(self.expr()?);
                        }
                        "repeat" if !is_every && repeat.is_none() => {
                            self.bump();
                            repeat = Some(self.expr()?);
                        }
                        "limit" if limit.is_none() => {
                            self.bump();
                            limit = Some(self.expr()?);
                        }
                        "until" if until.is_none() => {
                            self.bump();
                            until = Some(self.expr()?);
                        }
                        "first" | "repeat" | "limit" | "until" => {
                            self.err(wsp, "E002", format!("`{w}` is not allowed here"), None);
                            return Err(());
                        }
                        _ => break,
                    }
                }
                match &mut kind {
                    ArrKind::Every { first: f, .. } => *f = first,
                    ArrKind::Rate { table, .. } => table.repeat = repeat,
                }
                let body = self.block()?;
                Top::Arrive {
                    name,
                    kind,
                    limit,
                    until,
                    body,
                }
            }
            "process" => {
                self.bump();
                let name = self.decl_name()?;
                Top::Process {
                    name,
                    body: self.block()?,
                }
            }
            "run" => {
                self.bump();
                let (mut len, mut until_done) = (None, false);
                if self.is_id("until") {
                    self.bump();
                    self.expect_kw("done")?;
                    until_done = true;
                } else {
                    len = Some(self.expr()?);
                }
                let (mut warmup, mut reps, mut seed) = (None, None, None);
                while let T::Id(w) = self.tok().t.clone() {
                    let wsp = self.here();
                    if until_done && w == "warmup" {
                        self.err(
                            wsp,
                            "E025",
                            "`warmup` cannot be used with `run until done`".into(),
                            None,
                        );
                        return Err(());
                    }
                    let slot = match w.as_str() {
                        "warmup" => &mut warmup,
                        "reps" => &mut reps,
                        "seed" => &mut seed,
                        _ => break,
                    };
                    if slot.is_some() {
                        self.err(wsp, "E002", format!("`{w}` given twice"), None);
                        return Err(());
                    }
                    self.bump();
                    *slot = Some(self.expr()?);
                }
                Top::Run {
                    sp,
                    until_done,
                    len,
                    warmup,
                    reps,
                    seed,
                }
            }
            _ => {
                let msg = format!("expected a statement, found `{w}`");
                let help = suggest(w, TOP_WORDS.iter().copied());
                self.bump();
                self.err(sp, "E002", msg, help);
                return Err(());
            }
        };
        self.end_stmt()?;
        Ok(top)
    }
}
