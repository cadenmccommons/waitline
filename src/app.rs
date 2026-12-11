//! Command layer shared by the CLI and the MCP server: inputs in, text out. No printing, no exit.

use crate::engine::{
    self, Budget, Limit, Limits, MetricDiff, Report, RunError, RunOptions, TraceOptions,
};
use crate::ir::{Capacity, Model, RunSpec};
use crate::lang::{self, Diagnostic, Severity};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `code`: 0 ok, 1 model errors, 2 usage, 3 runtime failure.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Common {
    pub sets: Vec<(String, f64)>,
    pub reps: Option<u32>,
    pub seed: Option<u64>,
    pub threads: Option<usize>,
    pub json: bool,
    /// `run` only: show just these metrics (exact name or dotted prefix).
    pub metrics: Vec<String>,
    /// `run` only: raw `METRIC OP VALUE` conditions.
    pub chance: Vec<String>,
    /// Stored-value budget and wall-clock limit for the whole request.
    pub limits: Limits,
    /// Called over MCP: error text must not tell the caller to run CLI commands.
    pub mcp: bool,
}

/// Largest model file read, in bytes.
pub const MAX_FILE: u64 = 8 << 20;

/// Read a model file: a regular file of at most 8 MiB (a FIFO or device would block or never end).
pub fn read_model_file(path: &str) -> Result<String, String> {
    use std::io::Read;
    let bad = |e: &dyn std::fmt::Display| format!("cannot read {path}: {e}");
    let meta = std::fs::metadata(path).map_err(|e| bad(&e))?;
    if !meta.is_file() {
        return Err(bad(&"not a regular file"));
    }
    if meta.len() > MAX_FILE {
        return Err(bad(&"file is larger than 8 MiB"));
    }
    let mut s = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_FILE + 1).read_to_string(&mut s))
        .map_err(|e| bad(&e))?;
    if s.len() as u64 > MAX_FILE {
        return Err(bad(&"file is larger than 8 MiB"));
    }
    Ok(s)
}

/// Number of scenarios in a `vary` product, or an error text when it is 0, overflows or exceeds 64.
pub fn scenario_count(vary: &[(String, Vec<f64>)]) -> Result<usize, String> {
    let n = vary
        .iter()
        .try_fold(1usize, |a, v| a.checked_mul(v.1.len()))
        .filter(|n| *n <= 64);
    match n {
        Some(n) => Ok(n),
        None => Err("--vary gives more than 64 combinations; the limit is 64".to_string()),
    }
}

pub fn docs() -> &'static str {
    include_str!("../docs/reference.md")
}

// ------------------------------------------------------------------ numbers

/// `sig` significant digits; integers print as integers; never scientific; NaN/inf print as `-`.
fn fmt_sig(x: f64, sig: i32) -> String {
    if !x.is_finite() {
        return "-".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    let mag = x.abs().log10().floor() as i32;
    let dec = (sig - 1 - mag).max(0) as usize;
    let s = format!("{x:.dec$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn fmt(x: f64) -> String {
    fmt_sig(x, 4)
}

fn jn(x: f64) -> Value {
    Value::from(x)
}

fn jo(x: Option<f64>) -> Value {
    x.map_or(Value::Null, jn)
}

// ------------------------------------------------------------------ shared

fn run_spec(m: &Model) -> (u32, u64) {
    match &m.run {
        RunSpec::For { reps, seed, .. } | RunSpec::UntilDone { reps, seed } => (*reps, *seed),
    }
}

fn run_desc(length: Option<f64>, unit: &str, reps: u32) -> String {
    match length {
        Some(l) => format!("run {} {unit} x {reps} reps", fmt(l)),
        None => format!("run until done x {reps} reps"),
    }
}

fn diag_json(d: &Diagnostic) -> Value {
    json!({
        "severity": match d.severity { Severity::Error => "error", Severity::Warning => "warning" },
        "code": d.code, "message": d.message, "line": d.line, "col": d.col, "len": d.len,
        "help": d.help,
    })
}

fn diags_json(ds: &[Diagnostic]) -> Value {
    Value::Array(ds.iter().map(diag_json).collect())
}

fn params_json(m: &Model) -> Value {
    Value::Object(m.params.iter().map(|(k, v)| (k.clone(), jn(*v))).collect())
}

fn warn_json(w: &engine::Warning) -> Value {
    json!({"kind": w.kind, "message": w.message, "line": w.line})
}

fn out_json(v: Value) -> Outcome {
    Outcome {
        stdout: format!("{v}\n"),
        ..Outcome::default()
    }
}

/// Compile failure: rendered diagnostics (text) or `{"ok": false, ...}` (json). `scenario` names a compare scenario.
fn compile_err(
    ds: &[Diagnostic],
    src: &str,
    name: &str,
    json: bool,
    scenario: Option<(&str, &str)>,
) -> Outcome {
    if json {
        let mut v = json!({"ok": false, "diagnostics": diags_json(ds)});
        if let Some((l, p)) = scenario {
            v["scenario"] = json!({"label": l, "params": p});
        }
        let mut o = out_json(v);
        o.code = 1;
        return o;
    }
    let mut e = String::new();
    if let Some((l, p)) = scenario {
        let _ = writeln!(e, "scenario {l} ({p}):");
    }
    e.push_str(&lang::render(ds, src, name));
    Outcome {
        stderr: e,
        code: 1,
        ..Outcome::default()
    }
}

/// The engine's message plus, for a resource limit, what was exceeded and what to do about it.
fn limit_text(e: &RunError, mcp: bool) -> String {
    let (what, raise) = match (&e.limit, mcp) {
        (Some(Limit::Observations { max }), false) => (
            format!(
                "the run stored more than {max} values at once (observations, entities and queued events)"
            ),
            ", or raise --max-observations N",
        ),
        (Some(Limit::Observations { max }), true) => (
            format!(
                "the run stored more than {max} values at once (observations, entities and queued events)"
            ),
            "",
        ),
        (
            Some(Limit::Time {
                secs,
                reps_done,
                reps,
            }),
            mcp,
        ) => (
            format!(
                "stopped by the time limit of {} s after {reps_done} of {reps} replications finished",
                fmt_sig(*secs, 6)
            ),
            if mcp {
                ", or raise `time_limit`"
            } else {
                ", or raise --time-limit SECONDS"
            },
        ),
        (None, _) => return e.message.clone(),
    };
    let fewer = if matches!(e.limit, Some(Limit::Time { .. })) {
        "use fewer replications, a shorter run or a simpler model"
    } else {
        "use a shorter run or fewer replications"
    };
    format!("{what}; {fewer}{raise}")
}

fn run_err(
    e: &RunError,
    src: &str,
    name: &str,
    c: &Common,
    scenario: Option<(&str, &str)>,
) -> Outcome {
    let json = c.json;
    let message = limit_text(e, c.mcp);
    if json {
        let mut v = json!({"ok": false, "error": {
            "message": message, "line": e.line, "rep": e.rep, "time": jn(e.time)}});
        if let Some((l, p)) = scenario {
            v["scenario"] = json!({"label": l, "params": p});
        }
        let mut o = out_json(v);
        o.code = 3;
        return o;
    }
    let mut s = String::new();
    if let Some((l, p)) = scenario {
        let _ = writeln!(s, "scenario {l} ({p}):");
    }
    let _ = writeln!(s, "error: {message}");
    let at = format!("(replication {}, time {})", e.rep, fmt(e.time));
    match e.line {
        Some(l) => {
            let _ = writeln!(s, " --> {name}:{l} {at}");
            if let Some(t) = src.lines().nth(l as usize - 1) {
                let _ = writeln!(s, "  | {}", t.trim_end());
            }
        }
        None => {
            let _ = writeln!(s, " --> {name} {at}");
        }
    }
    Outcome {
        stderr: s,
        code: 3,
        ..Outcome::default()
    }
}

fn compile(
    src: &str,
    name: &str,
    sets: &[(String, f64)],
    json: bool,
) -> Result<(Model, Vec<Diagnostic>), Outcome> {
    lang::compile(src, sets).map_err(|d| compile_err(&d, src, name, json, None))
}

fn warn_text(w: &[Diagnostic], src: &str, name: &str) -> String {
    lang::render(w, src, name)
}

fn budget(c: &Common) -> Budget {
    Budget::new(c.limits)
}

fn engine_opts(c: &Common) -> RunOptions {
    RunOptions {
        reps: c.reps,
        seed: c.seed,
        threads: c.threads,
    }
}

// ------------------------------------------------------------------ metric names, chance

fn metric_matches(name: &str, q: &str) -> bool {
    name == q || name.strip_prefix(q).is_some_and(|t| t.starts_with('.'))
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Usage error for a metric name that matches nothing, with up to 5 close names.
fn no_metric<'a>(q: &str, names: impl Iterator<Item = &'a str>, mcp: bool) -> Outcome {
    let lq = q.to_lowercase();
    let mut c: Vec<(usize, &str)> = names
        .map(|n| {
            let ln = n.to_lowercase();
            let d = if ln.contains(&lq) || lq.contains(&ln) {
                0
            } else {
                edit_distance(&lq, &ln)
            };
            (d, n)
        })
        .collect();
    c.sort();
    c.dedup();
    let close: Vec<&str> = c.iter().take(5).map(|x| x.1).collect();
    let mut m = format!("waitline: no metric matches `{q}`");
    if !close.is_empty() {
        let _ = write!(m, "; did you mean {}?", close.join(", "));
    }
    m.push_str(if mcp {
        " Call `run` with `json: true` to list every name.\n"
    } else {
        " `waitline run FILE --json` lists every name.\n"
    });
    Outcome {
        stderr: m,
        code: 2,
        ..Outcome::default()
    }
}

struct Chance {
    condition: String,
    metric: String,
    op: &'static str,
    value: f64,
    count: u32,
    n: u32,
}

fn chance_usage(raw: &str) -> Outcome {
    Outcome {
        stderr: format!(
            "waitline: bad chance condition `{raw}`; expected 'METRIC OP VALUE' with OP one of < <= > >= and a plain number in the model unit, e.g. 'finish_time > 1560'\n"
        ),
        code: 2,
        ..Outcome::default()
    }
}

fn parse_chance(raw: &str, rep: &Report, mcp: bool) -> Result<Chance, Outcome> {
    let bad = || chance_usage(raw);
    let i = raw.find(['<', '>']).ok_or_else(bad)?;
    let metric = raw[..i].trim();
    let two = raw[i + 1..].starts_with('=');
    let op = match (&raw[i..=i], two) {
        ("<", false) => "<",
        ("<", true) => "<=",
        (_, false) => ">",
        (_, true) => ">=",
    };
    let value: f64 = raw[i + op.len()..].trim().parse().map_err(|_| bad())?;
    if metric.is_empty() || metric.contains(char::is_whitespace) || !value.is_finite() {
        return Err(bad());
    }
    let Some(m) = rep.metric(metric) else {
        return Err(no_metric(
            metric,
            rep.metrics.iter().map(|m| m.name.as_str()),
            mcp,
        ));
    };
    let vals = m.per_rep.iter().filter(|x| !x.is_nan());
    let hit = |x: f64| match op {
        "<" => x < value,
        "<=" => x <= value,
        ">" => x > value,
        _ => x >= value,
    };
    let (n, count) = vals.fold((0u32, 0u32), |(n, c), x| (n + 1, c + u32::from(hit(*x))));
    Ok(Chance {
        condition: format!("{metric} {op} {}", fmt_sig(value, 12)),
        metric: metric.to_string(),
        op,
        value,
        count,
        n,
    })
}

/// 95% Wilson score interval for `count` successes in `n` trials.
pub fn wilson(count: u32, n: u32) -> (f64, f64, f64) {
    let (k, n) = (f64::from(count), f64::from(n));
    let z = 1.959963984540054_f64;
    let p = k / n;
    let d = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / d;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / d;
    let lo = if count == 0 {
        0.0
    } else {
        (centre - half).max(0.0)
    };
    let hi = if count == n as u32 {
        1.0
    } else {
        (centre + half).min(1.0)
    };
    (p, lo, hi)
}

fn chance_json(c: &Chance) -> Value {
    if c.n == 0 {
        return json!({"condition": c.condition, "metric": c.metric, "op": c.op, "value": jn(c.value),
            "p": Value::Null, "low": Value::Null, "high": Value::Null, "count": 0, "n": 0});
    }
    let (p, lo, hi) = wilson(c.count, c.n);
    json!({"condition": c.condition, "metric": c.metric, "op": c.op, "value": jn(c.value),
        "p": jn(p), "low": jn(lo), "high": jn(hi), "count": c.count, "n": c.n})
}

fn chance_text(cs: &[Chance]) -> String {
    let mut s = String::from("\nchance\n");
    for c in cs {
        if c.n == 0 {
            let _ = writeln!(s, "  {}: no replication has a value", c.condition);
            continue;
        }
        let (p, lo, hi) = wilson(c.count, c.n);
        let f = |x| fmt_sig(x, 3);
        let _ = writeln!(
            s,
            "  {}: {} (95% CI {} to {}; {} of {} replications)",
            c.condition,
            f(p),
            f(lo),
            f(hi),
            c.count,
            c.n
        );
    }
    s
}

/// Percentile across the replications that have a value.
fn across(m: &engine::Metric, q: f64) -> f64 {
    let mut v: Vec<f64> = m.per_rep.iter().copied().filter(|x| !x.is_nan()).collect();
    v.sort_by(f64::total_cmp);
    engine::percentile_sorted(&v, q)
}

// ------------------------------------------------------------------ run

pub fn run(src: &str, name: &str, c: &Common, per_rep: bool) -> Outcome {
    let (model, warns) = match compile(src, name, &c.sets, c.json) {
        Ok(x) => x,
        Err(o) => return o,
    };
    let rep = match engine::run_with(&model, &engine_opts(c), &budget(c)) {
        Ok(r) => r,
        Err(e) => return run_err(&e, src, name, c, None),
    };
    for q in &c.metrics {
        if !rep.metrics.iter().any(|m| metric_matches(&m.name, q)) {
            return no_metric(q, rep.metrics.iter().map(|m| m.name.as_str()), c.mcp);
        }
    }
    let chances = match c
        .chance
        .iter()
        .map(|q| parse_chance(q, &rep, c.mcp))
        .collect()
    {
        Ok(v) => v,
        Err(o) => return o,
    };
    let chances: Vec<Chance> = chances;
    let shown = |n: &str| c.metrics.is_empty() || c.metrics.iter().any(|q| metric_matches(n, q));
    if c.json {
        let mut metrics = Map::new();
        for m in rep.metrics.iter().filter(|m| shown(&m.name)) {
            let mut o = Map::new();
            o.insert("mean".into(), jn(m.mean));
            o.insert("half_width".into(), jo(m.half_width));
            o.insert("min".into(), jn(m.min));
            o.insert("max".into(), jn(m.max));
            o.insert("n".into(), json!(m.n));
            if per_rep {
                o.insert(
                    "per_rep".into(),
                    Value::Array(m.per_rep.iter().map(|x| jn(*x)).collect()),
                );
            }
            if m.name == "finish_time" {
                o.insert(
                    "across_reps".into(),
                    json!({"p5": jn(across(m, 0.05)), "p50": jn(across(m, 0.5)), "p95": jn(across(m, 0.95))}),
                );
            }
            metrics.insert(m.name.clone(), Value::Object(o));
        }
        let mut v = json!({
            "waitline": VERSION, "model": name, "unit": rep.unit, "reps": rep.reps,
            "seed": rep.seed, "length": jo(rep.length), "warmup": jn(rep.warmup),
            "events": rep.events, "params": params_json(&model),
            "metrics": metrics,
            "warnings": rep.warnings.iter().map(warn_json).collect::<Vec<_>>(),
        });
        if !chances.is_empty() {
            v["chance"] = Value::Array(chances.iter().map(chance_json).collect());
        }
        if !warns.is_empty() {
            v["diagnostics"] = diags_json(&warns);
        }
        return out_json(v);
    }
    let mut s = format!(
        "waitline {VERSION} | {name} | {}",
        run_desc(rep.length, rep.unit, rep.reps)
    );
    if rep.length.is_some() {
        let _ = write!(s, " | warmup {}", fmt(rep.warmup));
    }
    let _ = writeln!(
        s,
        " | seed {} | times in {} | ± = 95% CI",
        rep.seed, rep.unit
    );
    if c.metrics.is_empty() {
        s.push_str(&text_report(&model, &rep));
    } else {
        for m in rep.metrics.iter().filter(|m| shown(&m.name)) {
            let pm = match m.half_width {
                Some(h) => format!("{} ±{}", fmt(m.mean), fmt(h)),
                None => fmt(m.mean),
            };
            let _ = writeln!(
                s,
                "{}  mean {pm}  min {}  max {}  ({} replications)",
                m.name,
                fmt(m.min),
                fmt(m.max),
                m.n
            );
        }
    }
    if !chances.is_empty() {
        s.push_str(&chance_text(&chances));
    }
    Outcome {
        stdout: s,
        stderr: warn_text(&warns, src, name),
        code: 0,
    }
}

fn text_report(m: &Model, r: &Report) -> String {
    let mean = |n: &str| r.metric(n).map_or("-".to_string(), |x| fmt(x.mean));
    let pm = |n: &str| match r.metric(n) {
        Some(x) => match x.half_width {
            Some(h) => format!("{} ±{}", fmt(x.mean), fmt(h)),
            None => fmt(x.mean),
        },
        None => "-".to_string(),
    };
    let mx = |n: &str| r.metric(n).map_or("-".to_string(), |x| fmt(x.max));
    let obs = |p: &str| {
        format!(
            "mean {}  sd {}  p50 {}  p90 {}  p99 {}  max {}",
            pm(&format!("{p}.mean")),
            mean(&format!("{p}.sd")),
            mean(&format!("{p}.p50")),
            mean(&format!("{p}.p90")),
            mean(&format!("{p}.p99")),
            mx(&format!("{p}.max")),
        )
    };
    let mut s = String::new();
    if !m.params.is_empty() {
        let p: Vec<String> = m.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let _ = writeln!(s, "params: {}", p.join(" "));
    }
    for src in &m.sources {
        let n = &src.name;
        let pre = format!("{n}.left.");
        let labels: Vec<String> = r
            .metrics
            .iter()
            .filter_map(|x| {
                x.name
                    .strip_prefix(&pre)
                    .map(|l| format!("{l} {}", fmt(x.mean)))
            })
            .collect();
        let mut left = mean(&format!("{n}.left"));
        if !labels.is_empty() {
            let _ = write!(left, " ({})", labels.join(", "));
        }
        let _ = write!(
            s,
            "\n{n}\n  arrived {}  left {left}  in system at end {}  wip {}\n  time in system  {}\n",
            mean(&format!("{n}.arrived")),
            mean(&format!("{n}.in_system_at_end")),
            pm(&format!("{n}.wip")),
            obs(&format!("{n}.time_in_system")),
        );
    }
    for res in &m.resources {
        let n = &res.name;
        let cap = match &res.capacity {
            Capacity::Fixed(c) => c.to_string(),
            Capacity::Schedule(_) => "scheduled".to_string(),
        };
        let _ = write!(
            s,
            "\n{n} (capacity {cap})\n  utilization {}  queue avg {}  queue max {}\n  wait  {}\n  served {}  reneged {}\n",
            pm(&format!("{n}.utilization")),
            pm(&format!("{n}.queue_length.avg")),
            mx(&format!("{n}.queue_length.max")),
            obs(&format!("{n}.wait")),
            mean(&format!("{n}.served")),
            mean(&format!("{n}.reneged")),
        );
    }
    if !m.records.is_empty() {
        s.push_str("\nrecords\n");
        let w = m.records.iter().map(|x| x.len()).max().unwrap_or(0);
        for n in &m.records {
            let _ = writeln!(s, "  {n:w$}  n {}  {}", mean(&format!("{n}.count")), obs(n));
        }
    }
    if let Some(f) = r.metric("finish_time") {
        let _ = write!(
            s,
            "\nfinish time  mean {}  p5 {}  p50 {}  p95 {}  min {}  max {}\n",
            pm("finish_time"),
            fmt(across(f, 0.05)),
            fmt(across(f, 0.5)),
            fmt(across(f, 0.95)),
            fmt(f.min),
            fmt(f.max)
        );
    }
    if !r.warnings.is_empty() {
        s.push_str("\nwarnings\n");
        for w in &r.warnings {
            let _ = writeln!(s, "  {}: {}", w.kind, w.message);
        }
    }
    s
}

// ------------------------------------------------------------------ check

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn check(src: &str, name: &str, sets: &[(String, f64)], json: bool) -> Outcome {
    let (m, warns) = match compile(src, name, sets, json) {
        Ok(x) => x,
        Err(o) => return o,
    };
    let (reps, seed) = run_spec(&m);
    let (length, warmup) = match &m.run {
        RunSpec::For { length, warmup, .. } => (Some(*length), *warmup),
        RunSpec::UntilDone { .. } => (None, 0.0),
    };
    let unit = m.unit.name();
    if json {
        return out_json(json!({
            "ok": true,
            "diagnostics": diags_json(&warns),
            "summary": {
                "resources": m.resources.len(), "arrivals": m.sources.len(),
                "processes": m.processes.len(), "steps": m.code.len(),
                "random_sites": m.sites.len(), "unit": unit, "length": jo(length),
                "warmup": jn(warmup), "reps": reps, "seed": seed,
            },
        }));
    }
    Outcome {
        stdout: format!(
            "ok: {}, {}, {}, {}, {}, {}\n",
            plural(m.resources.len(), "resource"),
            plural(m.sources.len(), "arrival"),
            plural(m.processes.len(), "process").replace("processs", "processes"),
            plural(m.code.len(), "step"),
            plural(m.sites.len(), "random site"),
            run_desc(length, unit, reps),
        ),
        stderr: warn_text(&warns, src, name),
        code: 0,
    }
}

// ------------------------------------------------------------------ trace

pub fn trace(src: &str, name: &str, c: &Common, rep: u32, limit: usize, from: f64) -> Outcome {
    let (seed, json) = (c.seed, c.json);
    let (m, warns) = match compile(src, name, &c.sets, json) {
        Ok(x) => x,
        Err(o) => return o,
    };
    let evs = match engine::trace_with(
        &m,
        &TraceOptions {
            seed,
            rep,
            limit,
            from,
        },
        &budget(c),
    ) {
        Ok(e) => e,
        Err(e) => return run_err(&e, src, name, c, None),
    };
    let seed = seed.unwrap_or(run_spec(&m).1);
    let unit = m.unit.name();
    let ent = |e: &engine::TraceEvent| {
        (e.entity != 0)
            .then(|| {
                m.sources
                    .get(e.source as usize)
                    .map(|s| format!("{}#{}", s.name, e.entity))
            })
            .flatten()
    };
    if json {
        let events: Vec<Value> = evs
            .iter()
            .map(|e| {
                json!({"time": jn(e.time), "entity": e.entity,
                    "source": (e.entity != 0).then(|| m.sources.get(e.source as usize).map(|s| s.name.clone())).flatten(),
                    "line": e.line, "what": e.what})
            })
            .collect();
        let mut v = json!({"waitline": VERSION, "model": name, "unit": unit, "seed": seed,
            "rep": rep, "events": events});
        if !warns.is_empty() {
            v["diagnostics"] = diags_json(&warns);
        }
        return out_json(v);
    }
    let rows: Vec<(String, String, String)> = evs
        .iter()
        .map(|e| {
            (
                format!("t={}", fmt_sig(e.time, 6)),
                ent(e).unwrap_or_else(|| "-".to_string()),
                format!("L{}", e.line),
            )
        })
        .collect();
    let w0 = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    let w1 = rows.iter().map(|r| r.1.len()).max().unwrap_or(0);
    let w2 = rows.iter().map(|r| r.2.len()).max().unwrap_or(0);
    let mut s = format!(
        "waitline {VERSION} | {name} | trace replication {rep} | seed {seed} | times in {unit} | {}\n",
        plural(evs.len(), "event")
    );
    for (r, e) in rows.iter().zip(&evs) {
        let _ = writeln!(s, "{:w0$}  {:w1$}  {:w2$}  {}", r.0, r.1, r.2, e.what);
    }
    Outcome {
        stdout: s,
        stderr: warn_text(&warns, src, name),
        code: 0,
    }
}

// ------------------------------------------------------------------ compare

fn label(i: usize) -> String {
    let c = |k: usize| (b'A' + k as u8) as char;
    if i < 26 {
        c(i).to_string()
    } else {
        format!("{}{}", c(i / 26 - 1), c(i % 26))
    }
}

/// The metrics `compare` shows without `--metric` / `--all`, looked up by name.
struct Defaults {
    exact: HashSet<String>,
    /// `SOURCE.left.` prefixes (one per arrival: every label counts).
    left: Vec<String>,
}

impl Defaults {
    fn new(m: &Model) -> Defaults {
        let mut exact: HashSet<String> = HashSet::from(["finish_time".to_string()]);
        let mut left = Vec::new();
        for s in &m.sources {
            exact.insert(format!("{}.time_in_system.mean", s.name));
            exact.insert(format!("{}.left", s.name));
            left.push(format!("{}.left.", s.name));
        }
        for r in &m.resources {
            for k in ["utilization", "wait.mean", "queue_length.avg"] {
                exact.insert(format!("{}.{k}", r.name));
            }
        }
        exact.extend(m.records.iter().map(|r| format!("{r}.mean")));
        Defaults { exact, left }
    }

    fn has(&self, n: &str) -> bool {
        self.exact.contains(n) || self.left.iter().any(|p| n.starts_with(p.as_str()))
    }
}

pub fn compare(
    src: &str,
    name: &str,
    vary: &[(String, Vec<f64>)],
    metrics: &[String],
    all: bool,
    c: &Common,
) -> Outcome {
    let usage = |m: String| Outcome {
        stderr: format!("waitline: {m}\n"),
        code: 2,
        ..Outcome::default()
    };
    if let Err(m) = scenario_count(vary) {
        return usage(m);
    }
    for (i, (n, _)) in vary.iter().enumerate() {
        if vary[..i].iter().any(|v| v.0 == *n) {
            return usage(format!(
                "--vary `{n}` is given twice; list all its values in one"
            ));
        }
    }
    let mut combos: Vec<Vec<f64>> = vec![vec![]];
    for (_, vals) in vary {
        combos = combos
            .iter()
            .flat_map(|p| {
                vals.iter().map(move |v| {
                    let mut p = p.clone();
                    p.push(*v);
                    p
                })
            })
            .collect();
    }
    let names: Vec<&String> = vary.iter().map(|v| &v.0).collect();
    let descs: Vec<String> = combos
        .iter()
        .map(|p| {
            let d: Vec<String> = names
                .iter()
                .zip(p)
                .map(|(n, v)| format!("{n}={v}"))
                .collect();
            if d.is_empty() {
                "no variation".to_string()
            } else {
                d.join(" ")
            }
        })
        .collect();
    let mut models = Vec::new();
    let mut first_warns = Vec::new();
    for (i, p) in combos.iter().enumerate() {
        let mut sets: Vec<(String, f64)> = c
            .sets
            .iter()
            .filter(|(n, _)| !names.contains(&n))
            .cloned()
            .collect();
        sets.extend(names.iter().zip(p).map(|(n, v)| ((*n).clone(), *v)));
        match lang::compile(src, &sets) {
            Ok((m, w)) => {
                if i == 0 {
                    first_warns = w;
                }
                models.push(m);
            }
            Err(d) => return compile_err(&d, src, name, c.json, Some((&label(i), &descs[i]))),
        }
    }
    let mut reports = Vec::new();
    let budget = budget(c); // one clock and one budget for the whole request
    for (i, m) in models.iter().enumerate() {
        match engine::run_with(m, &engine_opts(c), &budget) {
            Ok(r) => reports.push(r),
            Err(e) => return run_err(&e, src, name, c, Some((&label(i), &descs[i]))),
        }
    }
    let defaults: Vec<Defaults> = models.iter().map(Defaults::new).collect();
    // Metric selection, union over scenarios in first-seen order.
    let mut sel: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for (d, r) in defaults.iter().zip(&reports) {
        for x in &r.metrics {
            let pick = if all {
                true
            } else if metrics.is_empty() {
                d.has(&x.name)
            } else {
                metrics.iter().any(|q| metric_matches(&x.name, q))
            };
            if pick && seen.insert(x.name.clone()) {
                sel.push(x.name.clone());
            }
        }
    }
    for q in metrics {
        if !all && !sel.iter().any(|n| metric_matches(n, q)) {
            let names = reports
                .iter()
                .flat_map(|r| r.metrics.iter().map(|m| m.name.as_str()));
            return no_metric(q, names, c.mcp);
        }
    }
    let diffs: Vec<HashMap<String, MetricDiff>> = reports[1..]
        .iter()
        .map(|r| {
            engine::compare(&reports[0], r)
                .into_iter()
                .map(|d| (d.name.clone(), d))
                .collect()
        })
        .collect();
    let mean_of = |i: usize, n: &str| reports[i].metric(n).map(|m| m.mean);
    let r0 = &reports[0];
    let warns_all: Vec<(String, &engine::Warning)> = reports
        .iter()
        .enumerate()
        .flat_map(|(i, r)| r.warnings.iter().map(move |w| (label(i), w)))
        .collect();

    if c.json {
        let scen: Vec<Value> = models
            .iter()
            .enumerate()
            .map(|(i, m)| json!({"label": label(i), "params": params_json(m)}))
            .collect();
        let mets: Vec<Value> = sel
            .iter()
            .map(|n| {
                let values: Vec<Value> = (0..reports.len()).map(|i| jo(mean_of(i, n))).collect();
                let mut ds = vec![Value::Null];
                for d in &diffs {
                    ds.push(d.get(n).map_or(Value::Null, |d| {
                        json!({"diff": jn(d.diff), "half_width": jo(d.half_width), "distinguishable": d.distinguishable, "n": d.n})
                    }));
                }
                json!({"name": n, "values": values, "diffs": ds})
            })
            .collect();
        let mut v = json!({
            "waitline": VERSION, "model": name, "unit": r0.unit, "reps": r0.reps, "seed": r0.seed,
            "length": jo(r0.length), "warmup": jn(r0.warmup), "common_random_numbers": true,
            "scenarios": scen, "metrics": mets,
            "warnings": warns_all.iter().map(|(l, w)| {
                let mut o = warn_json(w);
                o["scenario"] = json!(l);
                o
            }).collect::<Vec<_>>(),
        });
        if !first_warns.is_empty() {
            v["diagnostics"] = diags_json(&first_warns);
        }
        return out_json(v);
    }

    let n = reports.len();
    let mut s = format!(
        "waitline {VERSION} | {name} | compare {} | {} | seed {} | times in {} | common random numbers | ± = 95% CI\n",
        plural(n, "scenario"),
        run_desc(r0.length, r0.unit, r0.reps),
        r0.seed,
        r0.unit
    );
    for (i, d) in descs.iter().enumerate() {
        let _ = writeln!(
            s,
            "{}: {d}{}",
            label(i),
            if i == 0 { " (baseline)" } else { "" }
        );
    }
    let mut head = vec!["metric".to_string()];
    head.extend((0..n).map(label));
    head.extend((1..n).map(|i| format!("{}-A", label(i))));
    let mut rows = vec![head];
    let mut fewest = u32::MAX;
    for m in &sel {
        let mut r = vec![m.clone()];
        r.extend((0..n).map(|i| mean_of(i, m).map_or("-".to_string(), fmt)));
        for d in &diffs {
            r.push(d.get(m).map_or("-".to_string(), |d| {
                let mut t = fmt(d.diff);
                if d.n < r0.reps {
                    t.push('*'); // directly after the number, unlike the distinguishable mark
                    fewest = fewest.min(d.n);
                }
                if let Some(h) = d.half_width {
                    let _ = write!(t, " ±{}", fmt(h));
                }
                if d.distinguishable {
                    t.push_str(" *");
                }
                t
            }));
        }
        rows.push(r);
    }
    let cols = rows[0].len();
    let widths: Vec<usize> = (0..cols)
        .map(|j| rows.iter().map(|r| r[j].chars().count()).max().unwrap_or(0))
        .collect();
    s.push('\n');
    for r in &rows {
        let line: Vec<String> = r
            .iter()
            .enumerate()
            .map(|(j, t)| format!("{t:w$}", w = widths[j]))
            .collect();
        let _ = writeln!(s, "{}", line.join("   ").trim_end());
    }
    s.push_str("* difference is distinguishable from 0 at 95% confidence\n");
    if fewest != u32::MAX {
        let _ = writeln!(
            s,
            "* directly after a difference: it uses only the replications where both scenarios have a value ({fewest} of {} at fewest)",
            r0.reps
        );
    }
    if !warns_all.is_empty() {
        s.push_str("\nwarnings\n");
        for (l, w) in &warns_all {
            let _ = writeln!(s, "  {l}: {}: {}", w.kind, w.message);
        }
    }
    Outcome {
        stdout: s,
        stderr: warn_text(&first_warns, src, name),
        code: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(fmt(9.27312), "9.273");
        assert_eq!(fmt(233.64), "233.6");
        assert_eq!(fmt(0.89414), "0.8941");
        assert_eq!(fmt(4.7100), "4.71");
        assert_eq!(fmt(1234.56), "1235");
        assert_eq!(fmt(480.0), "480");
        assert_eq!(fmt(-37.0), "-37");
        assert_eq!(fmt(123456789.0), "123456789");
        assert_eq!(fmt(0.00123456), "0.001235");
        assert_eq!(fmt(0.000001234), "0.000001234");
        assert_eq!(fmt(0.99996), "1");
        assert_eq!(fmt(-7.1304), "-7.13");
        assert_eq!(fmt(-0.0), "0");
        assert_eq!(fmt(f64::NAN), "-");
        assert_eq!(fmt(f64::INFINITY), "-");
        assert_eq!(fmt_sig(12.345678, 6), "12.3457");
        assert!(!fmt(1.5e12).contains('e'));
    }

    #[test]
    fn wilson_known_values() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 5e-4, "{a} vs {b}");
        let (p, lo, hi) = wilson(0, 10);
        assert_eq!(p, 0.0);
        assert_eq!(lo, 0.0);
        near(hi, 0.2775);
        let (_, lo, hi) = wilson(5, 10);
        near(lo, 0.2366);
        near(hi, 0.7634);
        let (p, lo, hi) = wilson(10, 10);
        assert_eq!(p, 1.0);
        near(lo, 0.7225);
        assert_eq!(hi, 1.0);
        let (p, lo, hi) = wilson(252, 2000);
        near(p, 0.126);
        near(lo, 0.1122);
        near(hi, 0.1411);
    }

    #[test]
    fn labels() {
        assert_eq!(label(0), "A");
        assert_eq!(label(25), "Z");
        assert_eq!(label(26), "AA");
        assert_eq!(label(63), "BL");
    }
}
