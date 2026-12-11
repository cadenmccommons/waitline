//! Name resolution, checks and lowering from the AST to `ir::Model`.
use std::collections::HashMap;

use super::parser::*;
use super::{Diagnostic, Severity, suggest};
use crate::ir::{self, Arrivals, BinOp, Capacity, Dist, Expr, Func, Instr, Model, Op, Pc, RunSpec};

const PH: Pc = u32::MAX;
const MAX_INT: f64 = 9007199254740992.0;
/// Diagnostics kept; past this the compiler stops looking for more.
const MAX_DIAGS: usize = 2000;
/// Operator chains up to this long lower to nested `Bin`; longer ones to a flat `Fold`.
const MAX_NEST: usize = 32;

#[derive(Clone, Copy)]
enum Kind {
    Let,
    Res(usize),
    Arr(usize),
    Proc(usize),
    Attr(usize),
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Let => "let",
        Kind::Res(_) => "resource",
        Kind::Arr(_) => "arrive",
        Kind::Proc(_) => "process",
        Kind::Attr(_) => "attribute",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// `let` value: no attributes, `age`, draws, state.
    Let,
    /// Must end up a constant (checked by the caller).
    Const,
    /// `arrive every/first`: no attributes or `age`.
    Arrive,
    Entity,
}

struct Lw<'a> {
    diags: Vec<Diagnostic>,
    sites: Vec<u32>,
    unit: ir::TimeUnit,
    names: HashMap<String, Kind>,
    lets: HashMap<String, (f64, usize)>,
    let_names: Vec<String>,
    let_sp: Vec<Sp>,
    let_used: Vec<bool>,
    res_names: Vec<String>,
    res_sp: Vec<Sp>,
    res_max: Vec<f64>,
    res_used: Vec<bool>,
    arr_names: Vec<String>,
    proc_names: Vec<String>,
    proc_sp: Vec<Sp>,
    proc_entry: Vec<Pc>,
    attrs: Vec<String>,
    records: Vec<String>,
    exits: Vec<String>,
    code: Vec<Instr>,
    goto_patches: Vec<(usize, usize)>,
    edges: Vec<(Option<usize>, usize)>,
    owner: Option<usize>,
    deferred: Vec<(usize, &'a [Step], Sp)>,
}

fn b2f(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// `+ 0.0` turns -0.0 into 0.0 (total_cmp orders -0.0 before 0.0).
fn fold_bin(op: BinOp, a: f64, b: f64) -> f64 {
    fold_bin_raw(op, a, b) + 0.0
}

fn fold_bin_raw(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        BinOp::Rem => a % b,
        BinOp::Lt => b2f(a < b),
        BinOp::Le => b2f(a <= b),
        BinOp::Gt => b2f(a > b),
        BinOp::Ge => b2f(a >= b),
        BinOp::Eq => b2f(a == b),
        BinOp::Ne => b2f(a != b),
        BinOp::And => b2f(a != 0.0 && b != 0.0),
        BinOp::Or => b2f(a != 0.0 || b != 0.0),
    }
}

fn fold_func(f: Func, a: &[f64]) -> f64 {
    fold_func_raw(f, a) + 0.0
}

fn fold_func_raw(f: Func, a: &[f64]) -> f64 {
    let x = a.first().copied().unwrap_or(0.0);
    match f {
        Func::Min => a.iter().copied().fold(x, f64::min),
        Func::Max => a.iter().copied().fold(x, f64::max),
        Func::Abs => x.abs(),
        Func::Floor => x.floor(),
        Func::Ceil => x.ceil(),
        Func::Round => x.round(),
    }
}

fn num(e: &Expr) -> Option<f64> {
    if let Expr::Num(v) = e { Some(*v) } else { None }
}

fn bx(e: Expr) -> Box<Expr> {
    Box::new(e)
}

impl<'a> Lw<'a> {
    fn push(
        &mut self,
        sev: Severity,
        sp: Sp,
        code: &'static str,
        msg: String,
        help: Option<String>,
    ) {
        if self.diags.len() < MAX_DIAGS {
            self.diags.push(Diagnostic {
                severity: sev,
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
    /// An error about a command-line override: it has no place in the source (`located` false).
    fn nowhere(&mut self, code: &'static str, message: String, help: Option<String>) {
        if !self.full() {
            self.diags.push(Diagnostic {
                severity: Severity::Error,
                code,
                message,
                line: 1,
                col: 1,
                len: 1,
                help,
                located: false,
            });
        }
    }
    fn err(&mut self, sp: Sp, code: &'static str, msg: impl Into<String>) {
        self.push(Severity::Error, sp, code, msg.into(), None);
    }
    fn err_h(&mut self, sp: Sp, code: &'static str, msg: impl Into<String>, help: Option<String>) {
        self.push(Severity::Error, sp, code, msg.into(), help);
    }
    fn warn(&mut self, sp: Sp, code: &'static str, msg: impl Into<String>, help: Option<String>) {
        self.push(Severity::Warning, sp, code, msg.into(), help);
    }

    fn full(&self) -> bool {
        self.diags.len() >= MAX_DIAGS
    }
    /// `suggest`, skipped once diagnostics are no longer collected.
    fn hint<'b>(&self, name: &str, cands: impl IntoIterator<Item = &'b str>) -> Option<String> {
        if self.full() {
            None
        } else {
            suggest(name, cands)
        }
    }

    fn declare(&mut self, n: &Name, k: Kind) {
        if let Some(prev) = self.names.get(&n.s).copied() {
            self.err(
                n.sp,
                "E010",
                format!("`{}` is already defined as a {}", n.s, kind_name(prev)),
            );
        } else {
            self.names.insert(n.s.clone(), k);
        }
    }

    fn idx16(&mut self, i: usize, sp: Sp) -> Option<u16> {
        match u16::try_from(i) {
            Ok(v) => Some(v),
            Err(_) => {
                self.err(sp, "E053", "too many names of this kind (limit 65535)");
                None
            }
        }
    }

    fn model_secs(&self) -> f64 {
        self.unit.seconds()
    }
    fn dur(&self, n: f64, secs: f64) -> f64 {
        if secs == self.model_secs() {
            n
        } else {
            n * secs / self.model_secs()
        }
    }

    // ---- constants ----
    fn cnum(&mut self, e: &Ex) -> Option<f64> {
        match self.expr(e, Mode::Const)? {
            Expr::Num(v) => Some(v),
            _ => {
                self.err(
                    e.sp,
                    "E033",
                    "expected a constant expression (numbers, durations and `let` names)",
                );
                None
            }
        }
    }
    /// A whole number in 0..=max (negatives are returned for the caller to classify).
    fn whole(&mut self, v: f64, sp: Sp, what: &str, max: f64) -> Option<f64> {
        if v.fract() != 0.0 || v > max {
            self.err(
                sp,
                "E028",
                format!("{what} must be a whole number (got {v})"),
            );
            None
        } else {
            Some(v)
        }
    }
    fn count(&mut self, e: &Ex, what: &str, min: f64, code: &'static str, max: f64) -> Option<f64> {
        let v = self.cnum(e)?;
        if v.fract() == 0.0 && v > max {
            self.err(
                e.sp,
                code,
                format!("{what} cannot be more than {max} (got {v})"),
            );
            return None;
        }
        let v = self.whole(v, e.sp, what, max)?;
        if v < min {
            self.err(e.sp, code, format!("{what} must be at least {min}"));
            return None;
        }
        Some(v)
    }

    // ---- name lookup ----
    fn res_lookup(&mut self, name: &str, sp: Sp) -> Option<usize> {
        match self.names.get(name).copied() {
            Some(Kind::Res(i)) => {
                self.res_used[i] = true;
                Some(i)
            }
            Some(k) => {
                self.err(
                    sp,
                    "E012",
                    format!("`{name}` is a {}, not a resource", kind_name(k)),
                );
                None
            }
            None => {
                let h = self.hint(name, self.res_names.iter().map(String::as_str));
                self.err_h(sp, "E012", format!("unknown resource `{name}`"), h);
                None
            }
        }
    }

    // ---- expressions ----
    fn expr(&mut self, e: &Ex, m: Mode) -> Option<Expr> {
        match &e.k {
            ExK::Num(n) => Some(Expr::Num(*n)),
            ExK::Dur(n, secs) => {
                let v = self.dur(*n, *secs);
                if !v.is_finite() {
                    self.err(e.sp, "E054", "number is too large");
                    return None;
                }
                Some(Expr::Num(v))
            }
            ExK::Name(s) => self.name_expr(s, e.sp, m),
            ExK::Now => {
                if m == Mode::Let {
                    self.err(e.sp, "E032", "`now` cannot be used in a `let`");
                    return None;
                }
                Some(Expr::Now)
            }
            ExK::Age => match m {
                Mode::Let => {
                    self.err(e.sp, "E031", "`age` cannot be used in a `let`");
                    None
                }
                Mode::Arrive => {
                    self.err(
                        e.sp,
                        "E034",
                        "`age` cannot be used in an `arrive` timing expression",
                    );
                    None
                }
                _ => Some(Expr::Age),
            },
            ExK::Neg(a) => {
                let a = self.expr(a, m)?;
                Some(match a {
                    Expr::Num(v) => Expr::Num(-v + 0.0),
                    a => Expr::Neg(bx(a)),
                })
            }
            ExK::Not(a) => {
                let a = self.expr(a, m)?;
                Some(match a {
                    Expr::Num(v) => Expr::Num(b2f(v == 0.0)),
                    a => Expr::Not(bx(a)),
                })
            }
            ExK::Bin(..) => self.bin_chain(e, m),
            ExK::Call { name, args, site } => self.call(e, name, args, *site, m),
            ExK::Pick { entries, site } => {
                if m == Mode::Let {
                    self.err(e.sp, "E032", "random draws cannot be used in a `let`");
                    return None;
                }
                if entries.is_empty() {
                    self.err(
                        e.sp,
                        "E038",
                        "`pick` needs at least one `value: weight` entry",
                    );
                    return None;
                }
                let (mut values, mut weights, mut ok) = (Vec::new(), Vec::new(), true);
                for (v, w) in entries {
                    match self.expr(v, m) {
                        Some(x) => values.push(x),
                        None => ok = false,
                    }
                    match self.cnum(w) {
                        Some(x) if x > 0.0 => weights.push(x),
                        Some(_) => {
                            self.err(w.sp, "E038", "`pick` weights must be greater than 0");
                            ok = false;
                        }
                        None => ok = false,
                    }
                }
                if !ok {
                    return None;
                }
                let sum: f64 = weights.iter().sum();
                let weights = weights.iter().map(|w| w / sum).collect();
                Some(Expr::Draw {
                    site: *site,
                    dist: Dist::Pick { values, weights },
                })
            }
        }
    }

    /// A left spine of binary operators, walked in a loop so a long chain does not recurse.
    fn bin_chain(&mut self, e: &Ex, m: Mode) -> Option<Expr> {
        let mut spine: Vec<(BinOp, &Ex, &Ex)> = Vec::new();
        let mut cur = e;
        while let ExK::Bin(op, l, r) = &cur.k {
            spine.push((*op, cur, r));
            cur = l;
        }
        let mut base = self.expr(cur, m);
        let mut steps: Vec<(BinOp, Expr)> = Vec::new();
        for (op, node, r) in spine.into_iter().rev() {
            let b = self.expr(r, m); // lowered even after a failure, for its diagnostics
            let (Some(a), Some(b)) = (base.take(), b) else {
                continue;
            };
            if matches!(op, BinOp::Div | BinOp::Rem) && num(&b) == Some(0.0) {
                self.err(node.sp, "E035", "division by zero");
                continue;
            }
            match (steps.is_empty(), num(&a), num(&b)) {
                (true, Some(x), Some(y)) => {
                    let v = fold_bin(op, x, y);
                    if v.is_finite() {
                        base = Some(Expr::Num(v));
                    } else {
                        self.err(
                            node.sp,
                            "E033",
                            "constant expression is not a finite number",
                        );
                    }
                }
                _ => {
                    steps.push((op, b));
                    base = Some(a);
                }
            }
        }
        let base = base?;
        if steps.len() > MAX_NEST {
            return Some(Expr::Fold(bx(base), steps));
        }
        Some(
            steps
                .into_iter()
                .fold(base, |a, (op, b)| Expr::Bin(op, bx(a), bx(b))),
        )
    }

    fn name_expr(&mut self, s: &str, sp: Sp, m: Mode) -> Option<Expr> {
        if let Some(&(v, i)) = self.lets.get(s) {
            self.let_used[i] = true;
            return Some(Expr::Num(v));
        }
        match self.names.get(s).copied() {
            Some(Kind::Attr(i)) => match m {
                Mode::Let => {
                    self.err(sp, "E031", "attributes cannot be used in a `let`");
                    None
                }
                Mode::Arrive => {
                    self.err(
                        sp,
                        "E034",
                        "attributes cannot be used in an `arrive` timing expression",
                    );
                    None
                }
                _ => Some(Expr::Attr(self.idx16(i, sp)?)),
            },
            Some(Kind::Let) => {
                self.err(
                    sp,
                    "E011",
                    format!("`{s}` is defined later; a `let` can only use earlier ones"),
                );
                None
            }
            Some(k @ (Kind::Res(_) | Kind::Arr(_) | Kind::Proc(_))) => {
                let help = match k {
                    Kind::Res(_) => Some(format!(
                        "use queue({s}), busy({s}), idle({s}) or capacity({s})"
                    )),
                    Kind::Arr(_) => Some(format!("use wip({s})")),
                    _ => None,
                };
                self.err_h(
                    sp,
                    "E011",
                    format!("`{s}` is a {}, not a value", kind_name(k)),
                    help,
                );
                None
            }
            None => {
                let cands = self
                    .let_names
                    .iter()
                    .chain(self.attrs.iter())
                    .map(String::as_str);
                let h = self.hint(s, cands);
                self.err_h(sp, "E011", format!("unknown name `{s}`"), h);
                None
            }
        }
    }

    fn call(&mut self, e: &Ex, name: &str, args: &[Ex], site: u32, m: Mode) -> Option<Expr> {
        let n = args.len();
        let arity_err = |lw: &mut Self, want: &str| {
            lw.err(e.sp, "E036", format!("`{name}` takes {want}, found {n}"));
        };
        if STATE_FNS.contains(&name) {
            if n != 1 {
                arity_err(self, "1 argument");
                return None;
            }
            if m == Mode::Let {
                self.err(e.sp, "E032", "state functions cannot be used in a `let`");
                return None;
            }
            let ExK::Name(r) = &args[0].k else {
                let what = if name == "wip" {
                    "an arrive name"
                } else {
                    "a resource name"
                };
                self.err(args[0].sp, "E048", format!("`{name}` expects {what}"));
                return None;
            };
            let sp = args[0].sp;
            if name == "wip" {
                return match self.names.get(r.as_str()).copied() {
                    Some(Kind::Arr(i)) => Some(Expr::Wip(self.idx16(i, sp)?)),
                    Some(k) => {
                        self.err(
                            sp,
                            "E013",
                            format!("`{r}` is a {}, not an arrive", kind_name(k)),
                        );
                        None
                    }
                    None => {
                        let h = self.hint(r, self.arr_names.iter().map(String::as_str));
                        self.err_h(sp, "E013", format!("unknown arrive `{r}`"), h);
                        None
                    }
                };
            }
            let i = self.res_lookup(r, sp)?;
            let i = self.idx16(i, sp)?;
            return Some(match name {
                "queue" => Expr::Queue(i),
                "busy" => Expr::Busy(i),
                "idle" => Expr::Idle(i),
                _ => Expr::CapacityOf(i),
            });
        }
        let f = match name {
            "min" => Some(Func::Min),
            "max" => Some(Func::Max),
            "abs" => Some(Func::Abs),
            "floor" => Some(Func::Floor),
            "ceil" => Some(Func::Ceil),
            "round" => Some(Func::Round),
            _ => None,
        };
        if let Some(f) = f {
            let variadic = matches!(f, Func::Min | Func::Max);
            if (variadic && n == 0) || (!variadic && n != 1) {
                arity_err(
                    self,
                    if variadic {
                        "at least 1 argument"
                    } else {
                        "1 argument"
                    },
                );
                return None;
            }
            let mut out = Vec::new();
            let mut ok = true;
            for a in args {
                match self.expr(a, m) {
                    Some(x) => out.push(x),
                    None => ok = false,
                }
            }
            if !ok {
                return None;
            }
            if let Some(vs) = out.iter().map(num).collect::<Option<Vec<f64>>>() {
                return Some(Expr::Num(fold_func(f, &vs)));
            }
            return Some(Expr::Call(f, out));
        }
        // distributions
        let want = match name {
            "exp" => 1,
            "tri" => 3,
            _ => 2,
        };
        if n != want {
            arity_err(
                self,
                &format!("{want} argument{}", if want == 1 { "" } else { "s" }),
            );
            return None;
        }
        if m == Mode::Let {
            self.err(e.sp, "E032", "random draws cannot be used in a `let`");
            return None;
        }
        let mut a = Vec::new();
        let mut ok = true;
        for x in args {
            match self.expr(x, m) {
                Some(v) => a.push(v),
                None => ok = false,
            }
        }
        if !ok {
            return None;
        }
        let c: Vec<Option<f64>> = a.iter().map(num).collect();
        let bad = |lw: &mut Self, msg: &str| {
            lw.err(e.sp, "E037", format!("invalid `{name}` arguments: {msg}"));
            None::<Expr>
        };
        let neg = |v: Option<f64>| v.is_some_and(|v| v <= 0.0);
        let mut it = a.into_iter();
        let (x, y, z) = (it.next(), it.next(), it.next());
        let (c0, c1) = (c[0], c.get(1).copied().flatten());
        let dist = match (name, x, y, z) {
            ("exp", Some(mean), _, _) => {
                if neg(c0) {
                    return bad(self, "mean must be greater than 0");
                }
                Dist::Exp { mean: bx(mean) }
            }
            ("uniform", Some(lo), Some(hi), _) => {
                if matches!((c0, c1), (Some(l), Some(h)) if l > h) {
                    return bad(self, "lo must not exceed hi");
                }
                Dist::Uniform {
                    lo: bx(lo),
                    hi: bx(hi),
                }
            }
            ("tri", Some(lo), Some(mode), Some(hi)) => {
                if let (Some(l), Some(md), Some(h)) = (c0, c1, c[2])
                    && (!(l <= md && md <= h) || l == h)
                {
                    return bad(self, "need lo <= mode <= hi and lo < hi");
                }
                Dist::Tri {
                    lo: bx(lo),
                    mode: bx(mode),
                    hi: bx(hi),
                }
            }
            ("normal", Some(mean), Some(sd), _) => {
                if c1.is_some_and(|v| v < 0.0) {
                    return bad(self, "sd must not be negative");
                }
                Dist::Normal {
                    mean: bx(mean),
                    sd: bx(sd),
                }
            }
            ("lognormal", Some(mean), Some(sd), _) => {
                if neg(c0) || c1.is_some_and(|v| v < 0.0) {
                    return bad(self, "mean must be greater than 0 and sd not negative");
                }
                Dist::Lognormal {
                    mean: bx(mean),
                    sd: bx(sd),
                }
            }
            ("erlang", Some(mean), Some(k), _) => {
                if neg(c0) {
                    return bad(self, "mean must be greater than 0");
                }
                if c1.is_some_and(|v| v.fract() != 0.0 || v < 1.0) {
                    return bad(self, "k must be a whole number of at least 1");
                }
                Dist::Erlang {
                    mean: bx(mean),
                    k: bx(k),
                }
            }
            ("gamma", Some(shape), Some(scale), _) => {
                if neg(c0) || neg(c1) {
                    return bad(self, "shape and scale must be greater than 0");
                }
                Dist::Gamma {
                    shape: bx(shape),
                    scale: bx(scale),
                }
            }
            ("weibull", Some(shape), Some(scale), _) => {
                if neg(c0) || neg(c1) {
                    return bad(self, "shape and scale must be greater than 0");
                }
                Dist::Weibull {
                    shape: bx(shape),
                    scale: bx(scale),
                }
            }
            _ => return None,
        };
        Some(Expr::Draw { site, dist })
    }

    // ---- tables ----
    /// Returns the table with raw (unconverted) values, checking times.
    fn table(&mut self, t: &super::parser::Table, rate: bool) -> Option<ir::Table> {
        let mut points: Vec<(f64, f64)> = Vec::new();
        let mut ok = true;
        if t.entries.is_empty() {
            self.err(
                t.sp,
                "E039",
                "a table needs at least one entry, starting at time 0",
            );
            return None;
        }
        for (i, en) in t.entries.iter().enumerate() {
            let (tv, vv) = (self.cnum(&en.t), self.cnum(&en.v));
            let (Some(tv), Some(mut vv)) = (tv, vv) else {
                ok = false;
                continue;
            };
            if i == 0 && tv != 0.0 {
                self.err(en.t.sp, "E039", "the first table time must be 0");
                ok = false;
            } else if let Some(&(prev, _)) = points.last()
                && tv <= prev
            {
                self.err(en.t.sp, "E040", "table times must strictly increase");
                ok = false;
            }
            if rate {
                if let Some(secs) = en.per {
                    vv = vv * self.model_secs() / secs;
                    if !vv.is_finite() {
                        self.err(en.v.sp, "E054", "number is too large");
                        ok = false;
                        continue;
                    }
                }
                if vv < 0.0 {
                    self.err(en.v.sp, "E042", "rates cannot be negative");
                    ok = false;
                }
            } else {
                if vv < 0.0 {
                    self.err(en.v.sp, "E030", "capacity cannot be negative");
                    ok = false;
                } else if self
                    .whole(vv, en.v.sp, "capacity", u32::MAX as f64)
                    .is_none()
                {
                    ok = false;
                }
            }
            points.push((tv, vv));
        }
        let mut period = None;
        if let Some(r) = &t.repeat {
            if let Some(p) = self.cnum(r) {
                if let Some(&(last, _)) = points.last()
                    && p <= last
                {
                    self.err(
                        r.sp,
                        "E041",
                        "`repeat` must be greater than the last table time",
                    );
                    ok = false;
                }
                period = Some(p);
            } else {
                ok = false;
            }
        }
        ok.then_some(ir::Table { points, period })
    }

    // ---- steps ----
    fn emit(&mut self, op: Op, line: u32) -> usize {
        self.code.push(Instr { op, line });
        self.code.len() - 1
    }

    /// True if control can run off the end of the code emitted since `start`.
    fn falls_through(&self, start: usize) -> bool {
        let end = self.code.len();
        let Some(last) = self.code[start.min(end)..].last() else {
            return true;
        };
        let terminal = matches!(last.op, Op::Leave { .. } | Op::Jump(PH));
        if !terminal {
            return true;
        }
        let end = end as Pc;
        self.code[start..].iter().any(|i| match &i.op {
            Op::Jump(t) => *t == end,
            Op::JumpIfNot { target, .. } => *target == end,
            Op::Branch {
                arms, otherwise, ..
            } => {
                // with the arms adding up to 100% the `otherwise` path is never taken
                (*otherwise == end && arms.last().is_none_or(|a| a.0 < 1.0))
                    || arms.iter().any(|a| a.1 == end)
            }
            Op::Seize {
                maxwait: Some(m), ..
            } => m.on_timeout == end,
            _ => false,
        })
    }

    fn patch(&mut self, at: usize, to: usize) {
        let to = to as Pc;
        if let Some(i) = self.code.get_mut(at) {
            match &mut i.op {
                Op::Jump(t) => *t = to,
                Op::JumpIfNot { target, .. } => *target = to,
                Op::Branch { otherwise, .. } => *otherwise = to,
                Op::Seize {
                    maxwait: Some(m), ..
                } => m.on_timeout = to,
                _ => {}
            }
        }
    }

    fn qty(&mut self, q: &Option<Ex>, res: usize) -> Option<u32> {
        let Some(q) = q else { return Some(1) };
        let v = self.cnum(q)?;
        let v = self.whole(v, q.sp, "quantity", u32::MAX as f64)?;
        let max = self.res_max.get(res).copied().unwrap_or(f64::MAX);
        if v < 1.0 {
            self.err(q.sp, "E044", "quantity must be at least 1");
            None
        } else if v > max {
            let n = self.res_names.get(res).cloned().unwrap_or_default();
            self.err(
                q.sp,
                "E044",
                format!("quantity {v} exceeds the largest capacity ({max}) of `{n}`"),
            );
            None
        } else {
            Some(v as u32)
        }
    }

    fn seize(&mut self, a: &'a SeizeArgs, line: u32) -> Option<(u16, u32)> {
        let r = self.res_lookup(&a.res.s, a.res.sp);
        let qty = match r {
            Some(i) => self.qty(&a.qty, i),
            None => {
                if let Some(q) = &a.qty {
                    self.cnum(q);
                }
                None
            }
        };
        let prio = match &a.prio {
            Some(p) => self.expr(p, Mode::Entity),
            None => Some(Expr::Num(0.0)),
        };
        let mw = a
            .maxwait
            .as_ref()
            .map(|(sp, w, b)| (self.expr(w, Mode::Entity), *sp, b));
        let (i, qty, priority) = (r?, qty?, prio?);
        let res = self.idx16(i, a.res.sp)?;
        let pc = self.code.len();
        let maxwait = match mw {
            Some((Some(wait), sp, b)) => {
                self.deferred.push((pc, b.as_slice(), sp));
                Some(ir::MaxWait {
                    wait,
                    on_timeout: PH,
                })
            }
            Some((None, ..)) => return None,
            None => None,
        };
        self.emit(
            Op::Seize {
                res,
                qty,
                priority,
                maxwait,
            },
            line,
        );
        Some((res, qty))
    }

    fn collect_attrs(&mut self, ss: &[Step]) {
        for s in ss {
            match &s.k {
                StepK::Set(n, _) => match self.names.get(&n.s) {
                    Some(Kind::Attr(_)) => {}
                    Some(_) => self.declare(n, Kind::Attr(0)),
                    None => {
                        self.names.insert(n.s.clone(), Kind::Attr(self.attrs.len()));
                        self.attrs.push(n.s.clone());
                    }
                },
                StepK::Seize(a) | StepK::Use(a, _) => {
                    if let Some((_, _, b)) = &a.maxwait {
                        self.collect_attrs(b);
                    }
                }
                StepK::Branch { arms, els, .. } => {
                    for a in arms {
                        self.collect_attrs(&a.2);
                    }
                    if let Some(e) = els {
                        self.collect_attrs(e);
                    }
                }
                StepK::If { arms, els } => {
                    for a in arms {
                        self.collect_attrs(&a.2);
                    }
                    if let Some(e) = els {
                        self.collect_attrs(e);
                    }
                }
                _ => {}
            }
        }
    }

    fn seize_check(&mut self, ss: &[Step], top: bool) {
        for (i, s) in ss.iter().enumerate() {
            let StepK::Seize(a) = &s.k else { continue };
            let mut released = false;
            let mut left = false;
            for t in &ss[i + 1..] {
                match &t.k {
                    StepK::Release(r, _) if r.s == a.res.s => {
                        released = true;
                        break;
                    }
                    StepK::Goto(_) => {
                        released = true;
                        break;
                    }
                    StepK::Leave(_) => {
                        left = true;
                        break;
                    }
                    _ => {}
                }
            }
            if !released && (left || top) {
                let r = &a.res.s;
                self.warn(
                    s.sp,
                    "W005",
                    format!("`seize {r}` is never released before the entity leaves"),
                    Some(format!("add `release {r}` or use `use {r} for ...`")),
                );
            }
        }
    }

    fn steps(&mut self, ss: &'a [Step], top: bool) {
        self.seize_check(ss, top);
        let (mut dead, mut warned) = (false, false);
        for s in ss {
            if self.full() {
                return;
            }
            if dead && !warned {
                warned = true;
                self.warn(
                    s.sp,
                    "W004",
                    "unreachable step (it follows a `leave` or `goto`)",
                    None,
                );
            }
            self.step(s);
            if matches!(s.k, StepK::Leave(_) | StepK::Goto(_)) {
                dead = true;
            }
        }
    }

    fn step(&mut self, s: &'a Step) {
        let line = s.sp.line;
        match &s.k {
            StepK::Seize(a) => {
                self.seize(a, line);
            }
            StepK::Use(a, d) => {
                let r = self.seize(a, line);
                let dur = self.expr(d, Mode::Entity);
                if let (Some((res, qty)), Some(dur)) = (r, dur) {
                    self.emit(Op::Delay(dur), line);
                    self.emit(Op::Release { res, qty }, line);
                }
            }
            StepK::Delay(d) => {
                if let Some(d) = self.expr(d, Mode::Entity) {
                    self.emit(Op::Delay(d), line);
                }
            }
            StepK::Release(r, q) => {
                let i = self.res_lookup(&r.s, r.sp);
                let qty = match i {
                    Some(i) => self.qty(q, i),
                    None => None,
                };
                if let (Some(i), Some(qty)) = (i, qty)
                    && let Some(res) = self.idx16(i, r.sp)
                {
                    self.emit(Op::Release { res, qty }, line);
                }
            }
            StepK::Set(n, v) => {
                let v = self.expr(v, Mode::Entity);
                if let (Some(Kind::Attr(i)), Some(v)) = (self.names.get(&n.s).copied(), v)
                    && let Some(attr) = self.idx16(i, n.sp)
                {
                    self.emit(Op::Set { attr, value: v }, line);
                }
            }
            StepK::Record(n, v) => {
                let v = self.expr(v, Mode::Entity);
                if let Some(k) = self.names.get(&n.s).copied()
                    && matches!(k, Kind::Res(_) | Kind::Arr(_))
                {
                    self.err(
                        n.sp,
                        "E016",
                        format!("record name `{}` is already a {} name", n.s, kind_name(k)),
                    );
                    return;
                }
                let i = match self.records.iter().position(|r| *r == n.s) {
                    Some(i) => i,
                    None => {
                        self.records.push(n.s.clone());
                        self.records.len() - 1
                    }
                };
                if let (Some(record), Some(v)) = (self.idx16(i, n.sp), v) {
                    self.emit(Op::Record { record, value: v }, line);
                }
            }
            StepK::Goto(n) => match self.names.get(&n.s).copied() {
                Some(Kind::Proc(i)) => {
                    let pc = self.emit(Op::Jump(PH), line);
                    self.goto_patches.push((pc, i));
                    self.edges.push((self.owner, i));
                }
                other => {
                    let (m, h) = match other {
                        Some(k) => (
                            format!("`{}` is a {}, not a process", n.s, kind_name(k)),
                            None,
                        ),
                        None => (
                            format!("unknown process `{}`", n.s),
                            self.hint(&n.s, self.proc_names.iter().map(String::as_str)),
                        ),
                    };
                    self.err_h(n.sp, "E014", m, h);
                }
            },
            StepK::Leave(l) => {
                let exit = match l {
                    None => 0,
                    Some(n) => match self.exits.iter().position(|e| *e == n.s) {
                        Some(i) => i,
                        None => {
                            self.exits.push(n.s.clone());
                            self.exits.len() - 1
                        }
                    },
                };
                let sp = l.as_ref().map_or(s.sp, |n| n.sp);
                if let Some(exit) = self.idx16(exit, sp) {
                    self.emit(Op::Leave { exit }, line);
                }
            }
            StepK::If { arms, els } => {
                // One pass over the arms: the same code as nesting each `else if` in the last else.
                let mut jumps = Vec::new();
                for (k, (sp, cond, then)) in arms.iter().enumerate() {
                    let c = self.expr(cond, Mode::Entity).unwrap_or(Expr::Num(0.0));
                    let j = self.emit(
                        Op::JumpIfNot {
                            cond: c,
                            target: PH,
                        },
                        sp.line,
                    );
                    let ts = self.code.len();
                    self.steps(then, false);
                    if (k + 1 < arms.len() || els.is_some()) && self.falls_through(ts) {
                        jumps.push(self.emit(Op::Jump(PH), sp.line));
                    }
                    self.patch(j, self.code.len());
                }
                if let Some(e) = els {
                    self.steps(e, false);
                }
                for j in jumps {
                    self.patch(j, self.code.len());
                }
            }
            StepK::Branch { site, arms, els } => {
                let b = self.emit(
                    Op::Branch {
                        site: *site,
                        arms: Vec::new(),
                        otherwise: PH,
                    },
                    line,
                );
                let (mut sum, mut table, mut jumps) = (0.0f64, Vec::new(), Vec::new());
                for (k, (pct, psp, body)) in arms.iter().enumerate() {
                    if !(*pct > 0.0 && *pct <= 100.0) {
                        self.err(
                            *psp,
                            "E045",
                            format!("branch percentage must be in (0, 100], got {pct}"),
                        );
                    }
                    sum += pct;
                    if sum > 100.0 + 1e-9 {
                        self.err(
                            *psp,
                            "E046",
                            format!("branch percentages add up to {sum}%, more than 100%"),
                        );
                    }
                    let at = self.code.len();
                    // totals within 1e-9 of 100% leave nothing for `otherwise`
                    let cum = if sum >= 100.0 - 1e-9 {
                        1.0
                    } else {
                        sum / 100.0
                    };
                    table.push((cum, at as Pc));
                    self.steps(body, false);
                    if !(k + 1 == arms.len() && els.is_none()) && self.falls_through(at) {
                        jumps.push(self.emit(Op::Jump(PH), line));
                    }
                }
                let otherwise = self.code.len();
                if let Some(e) = els {
                    self.steps(e, false);
                }
                let end = self.code.len();
                for j in jumps {
                    self.patch(j, end);
                }
                if let Some(Instr {
                    op:
                        Op::Branch {
                            arms, otherwise: o, ..
                        },
                    ..
                }) = self.code.get_mut(b)
                {
                    *arms = table;
                    *o = otherwise as Pc;
                }
            }
        }
    }

    /// An `arrive` or `process` body; returns its entry pc.
    fn body(&mut self, ss: &'a [Step], line: u32) -> Pc {
        let start = self.code.len();
        self.steps(ss, true);
        if self.falls_through(start) {
            let l = ss.last().map_or(line, |s| s.sp.line);
            self.emit(Op::Leave { exit: 0 }, l);
        }
        let mut i = 0;
        while i < self.deferred.len() {
            let (pc, blk, sp) = self.deferred[i];
            let at = self.code.len();
            self.patch(pc, at);
            self.steps(blk, false);
            if self.falls_through(at) {
                self.err(
                    sp,
                    "E047",
                    "a `maxwait` block must end in `leave` or `goto`",
                );
            }
            i += 1;
        }
        self.deferred.clear();
        start as Pc
    }
}

pub fn lower(
    tops: &[Top],
    sites: Vec<u32>,
    overrides: &[(String, f64)],
    diags: Vec<Diagnostic>,
) -> Result<(Model, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut lw = Lw {
        diags,
        sites,
        unit: ir::TimeUnit::Minutes,
        names: HashMap::new(),
        lets: HashMap::new(),
        let_names: Vec::new(),
        let_sp: Vec::new(),
        let_used: Vec::new(),
        res_names: Vec::new(),
        res_sp: Vec::new(),
        res_max: Vec::new(),
        res_used: Vec::new(),
        arr_names: Vec::new(),
        proc_names: Vec::new(),
        proc_sp: Vec::new(),
        proc_entry: Vec::new(),
        attrs: Vec::new(),
        records: Vec::new(),
        exits: vec!["done".to_string()],
        code: Vec::new(),
        goto_patches: Vec::new(),
        edges: Vec::new(),
        owner: None,
        deferred: Vec::new(),
    };
    let model = lw.run(tops, overrides);
    let mut diags = lw.diags;
    if diags.iter().any(|d| d.severity == Severity::Error) {
        // whole-model warnings are distorted by the errors (a typo makes a resource look unused)
        diags.retain(|d| !matches!(d.code, "W001" | "W002" | "W003"));
    }
    diags.sort_by_key(|d| (d.line, d.col));
    match model {
        Some(m) if !diags.iter().any(|d| d.severity == Severity::Error) => Ok((m, diags)),
        _ => Err(diags),
    }
}

impl<'a> Lw<'a> {
    fn run(&mut self, tops: &'a [Top], overrides: &[(String, f64)]) -> Option<Model> {
        let top_sp = Sp {
            line: 1,
            col: 1,
            len: 1,
        };
        // units
        let mut seen_unit = false;
        for t in tops {
            if let Top::Unit(u, sp) = t {
                if seen_unit {
                    self.err(*sp, "E022", "more than one `unit` statement");
                } else {
                    self.unit = *u;
                    seen_unit = true;
                }
            }
        }
        // declarations
        for t in tops {
            match t {
                Top::Let(n, _) => {
                    self.declare(n, Kind::Let);
                    self.let_names.push(n.s.clone());
                    self.let_sp.push(n.sp);
                    self.let_used.push(false);
                }
                Top::Resource { name, .. } => {
                    self.declare(name, Kind::Res(self.res_names.len()));
                    self.res_names.push(name.s.clone());
                    self.res_sp.push(name.sp);
                    self.res_max.push(f64::MAX);
                    self.res_used.push(false);
                }
                Top::Arrive { name, .. } => {
                    self.declare(name, Kind::Arr(self.arr_names.len()));
                    self.arr_names.push(name.s.clone());
                }
                Top::Process { name, .. } => {
                    self.declare(name, Kind::Proc(self.proc_names.len()));
                    self.proc_names.push(name.s.clone());
                    self.proc_sp.push(name.sp);
                    self.proc_entry.push(PH);
                }
                _ => {}
            }
        }
        for t in tops {
            match t {
                Top::Arrive { body, .. } | Top::Process { body, .. } => self.collect_attrs(body),
                _ => {}
            }
        }
        for (n, _) in overrides {
            if !self.let_names.contains(n) {
                let h = self.hint(n, self.let_names.iter().map(String::as_str));
                self.nowhere("E015", format!("override `{n}` names no `let`"), h);
            }
        }
        // lets
        let mut params = Vec::new();
        let mut li = 0;
        for t in tops {
            let Top::Let(n, e) = t else { continue };
            let idx = li;
            li += 1;
            let ov = overrides
                .iter()
                .rev()
                .find(|(o, _)| *o == n.s)
                .map(|(_, v)| *v);
            let v = match ov {
                Some(v) if v.is_finite() => Some(v),
                Some(_) => {
                    self.nowhere(
                        "E028",
                        format!("override `{}` must be a finite number", n.s),
                        None,
                    );
                    None
                }
                None => match self.expr(e, Mode::Let) {
                    Some(Expr::Num(v)) => Some(v),
                    Some(_) => {
                        self.err(e.sp, "E033", "a `let` must be a constant expression");
                        None
                    }
                    None => None,
                },
            };
            if let Some(v) = v {
                if self.names.get(&n.s).is_some_and(|k| matches!(k, Kind::Let)) {
                    self.lets.entry(n.s.clone()).or_insert((v, idx));
                }
                params.push((n.s.clone(), v));
            }
        }
        // resources
        let mut resources = Vec::new();
        let mut ri = 0;
        for t in tops {
            let Top::Resource { name, cap, lifo } = t else {
                continue;
            };
            let idx = ri;
            ri += 1;
            let capacity = match cap {
                Cap::Fixed(e) => self.cnum(e).and_then(|v| {
                    if v < 0.0 {
                        self.err(e.sp, "E030", "capacity cannot be negative");
                        return None;
                    }
                    let v = self.whole(v, e.sp, "capacity", u32::MAX as f64)?;
                    self.res_max[idx] = v;
                    Some(Capacity::Fixed(v as u32))
                }),
                Cap::Sched(tb) => self.table(tb, false).map(|t| {
                    self.res_max[idx] = t.points.iter().fold(0.0, |m, p| f64::max(m, p.1));
                    Capacity::Schedule(t)
                }),
            };
            if let Some(c) = &capacity
                && self.res_max[idx] == 0.0
            {
                let _ = c;
                self.err(
                    name.sp,
                    "E043",
                    format!("resource `{}` has capacity 0 everywhere", name.s),
                );
            }
            if let Some(capacity) = capacity {
                resources.push(ir::Resource {
                    name: name.s.clone(),
                    capacity,
                    lifo: *lifo,
                    line: name.sp.line,
                });
            }
        }
        // sources, processes, run
        let (mut sources, mut processes) = (Vec::new(), Vec::new());
        let mut run: Option<RunSpec> = None;
        let (mut runs, mut pi) = (0, 0);
        let mut until_done_run = false;
        let mut open_arrives: Vec<(Sp, String)> = Vec::new();
        for t in tops {
            match t {
                Top::Arrive {
                    name,
                    kind,
                    limit,
                    until,
                    body,
                } => {
                    let arrivals = match kind {
                        ArrKind::Every { gap, first } => {
                            let g = self.expr(gap, Mode::Arrive);
                            let f = first.as_ref().map(|f| self.expr(f, Mode::Arrive));
                            match (g, f) {
                                (Some(gap), None) => Some(Arrivals::Every { gap, first: None }),
                                (Some(gap), Some(Some(f))) => Some(Arrivals::Every {
                                    gap,
                                    first: Some(f),
                                }),
                                _ => None,
                            }
                        }
                        ArrKind::Rate { table, site } => self.table(table, true).map(|table| {
                            if !table.points.iter().any(|p| p.1 > 0.0) {
                                self.err(
                                    table_sp(kind),
                                    "E042",
                                    "at least one rate must be greater than 0",
                                );
                            }
                            Arrivals::Rate { table, site: *site }
                        }),
                    };
                    let limit_v = limit
                        .as_ref()
                        .and_then(|e| self.count(e, "`limit`", 0.0, "E028", MAX_INT));
                    let until_v = until.as_ref().and_then(|e| {
                        let v = self.cnum(e)?;
                        if v < 0.0 {
                            self.err(e.sp, "E028", "`until` cannot be negative");
                            return None;
                        }
                        Some(v)
                    });
                    if limit.is_none() && until.is_none() {
                        open_arrives.push((name.sp, name.s.clone()));
                    }
                    self.owner = None;
                    let entry = self.body(body, name.sp.line);
                    if let Some(arrivals) = arrivals {
                        sources.push(ir::Source {
                            name: name.s.clone(),
                            arrivals,
                            limit: limit_v.map(|v| v as u64),
                            until: until_v,
                            entry,
                            line: name.sp.line,
                        });
                    }
                }
                Top::Process { name, body } => {
                    let idx = pi;
                    pi += 1;
                    self.owner = Some(idx);
                    let entry = self.body(body, name.sp.line);
                    self.proc_entry[idx] = entry;
                    processes.push((name.s.clone(), entry));
                }
                Top::Run {
                    sp,
                    until_done,
                    len,
                    warmup,
                    reps,
                    seed,
                } => {
                    runs += 1;
                    if runs > 1 {
                        self.err(*sp, "E021", "more than one `run` statement");
                        continue;
                    }
                    until_done_run = *until_done;
                    let reps_v = match reps {
                        Some(e) => self.count(e, "`reps`", 1.0, "E027", 1_000_000.0),
                        None => Some(100.0),
                    };
                    let seed_v = match seed {
                        Some(e) => self.count(e, "`seed`", 0.0, "E028", MAX_INT),
                        None => Some(1.0),
                    };
                    let (Some(reps_v), Some(seed_v)) = (reps_v, seed_v) else {
                        continue;
                    };
                    let (reps, seed) = (reps_v as u32, seed_v as u64);
                    if *until_done {
                        run = Some(RunSpec::UntilDone { reps, seed });
                        continue;
                    }
                    let l = len.as_ref().and_then(|e| {
                        let v = self.cnum(e)?;
                        if v <= 0.0 {
                            self.err(e.sp, "E026", "run length must be greater than 0");
                            return None;
                        }
                        Some(v)
                    });
                    let w = match warmup {
                        Some(e) => self.cnum(e).map(|v| (v, e.sp)),
                        None => Some((0.0, *sp)),
                    };
                    if let (Some(length), Some((warmup, wsp))) = (l, w) {
                        if warmup < 0.0 || warmup >= length {
                            self.err(
                                wsp,
                                "E025",
                                "warmup must be at least 0 and less than the run length",
                            );
                        } else {
                            run = Some(RunSpec::For {
                                length,
                                warmup,
                                reps,
                                seed,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        if runs == 0 {
            self.err(top_sp, "E020", "missing `run` statement");
        }
        if sources.len() + open_arrives.len() == 0
            && !tops.iter().any(|t| matches!(t, Top::Arrive { .. }))
        {
            self.err(top_sp, "E023", "the model has no `arrive`");
        }
        if until_done_run {
            for (sp, n) in open_arrives {
                self.err_h(
                    sp,
                    "E024",
                    format!("`run until done` needs `limit` or `until` on `arrive {n}`"),
                    Some("add `limit N` or `until T`".into()),
                );
            }
        }
        // goto patches
        for &(pc, p) in &self.goto_patches.clone() {
            let to = self.proc_entry.get(p).copied().unwrap_or(PH);
            if let Some(Instr {
                op: Op::Jump(t), ..
            }) = self.code.get_mut(pc)
            {
                *t = to;
            }
        }
        // warnings
        let mut reached = vec![false; self.proc_names.len()];
        let mut changed = true;
        for &(o, t) in &self.edges {
            if o.is_none() {
                reached[t] = true;
            }
        }
        while changed {
            changed = false;
            for &(o, t) in &self.edges {
                if let Some(o) = o
                    && reached[o]
                    && !reached[t]
                {
                    reached[t] = true;
                    changed = true;
                }
            }
        }
        for (i, r) in reached.iter().enumerate() {
            if !r {
                let (sp, n) = (self.proc_sp[i], self.proc_names[i].clone());
                self.warn(
                    sp,
                    "W003",
                    format!("process `{n}` is never reached by a `goto`"),
                    None,
                );
            }
        }
        for i in 0..self.let_names.len() {
            if !self.let_used[i] {
                let (sp, n) = (self.let_sp[i], self.let_names[i].clone());
                self.warn(sp, "W001", format!("`let {n}` is never used"), None);
            }
        }
        for i in 0..self.res_names.len() {
            if !self.res_used[i] {
                let (sp, n) = (self.res_sp[i], self.res_names[i].clone());
                self.warn(sp, "W002", format!("resource `{n}` is never used"), None);
            }
        }
        Some(Model {
            unit: self.unit,
            params,
            resources,
            sources,
            processes,
            code: std::mem::take(&mut self.code),
            exits: std::mem::take(&mut self.exits),
            attrs: std::mem::take(&mut self.attrs),
            records: std::mem::take(&mut self.records),
            sites: std::mem::take(&mut self.sites),
            run: run?,
        })
    }
}

fn table_sp(k: &ArrKind) -> Sp {
    match k {
        ArrKind::Rate { table, .. } => table.sp,
        ArrKind::Every { gap, .. } => gap.sp,
    }
}
