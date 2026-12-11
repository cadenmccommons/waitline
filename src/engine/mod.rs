//! The simulation engine: `Model` in, statistics out. Semantics: docs/semantics.md.

mod dist;
mod report;
mod rng;
mod sim;
mod stats;

use crate::ir::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::time::Instant;

pub use report::compare;
pub use stats::{percentile_sorted, t975};

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub reps: Option<u32>,
    pub seed: Option<u64>,
    pub threads: Option<usize>,
}

/// Most replications a run may ask for (model text, `--reps`, tool argument).
pub const MAX_REPS: u32 = 1_000_000;

/// Resource limits for one request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Stored values (observations, entity slots, calendar entries) alive at once, summed over
    /// the replications running in parallel.
    pub max_observations: u64,
    /// Wall-clock seconds for the whole request; `None` for no limit.
    pub time_limit: Option<f64>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_observations: 100_000_000,
            time_limit: None,
        }
    }
}

/// Live budget for one request; share one across every `run_with` / `trace_with` call of it.
pub struct Budget {
    limits: Limits,
    used: AtomicI64,
    start: Instant,
}

impl Budget {
    pub fn new(limits: Limits) -> Budget {
        Budget {
            limits,
            used: AtomicI64::new(0),
            start: Instant::now(),
        }
    }
    pub(crate) fn max(&self) -> i64 {
        i64::try_from(self.limits.max_observations).unwrap_or(i64::MAX)
    }
    pub(crate) fn add(&self, delta: i64) -> i64 {
        self.used.fetch_add(delta, Ordering::Relaxed) + delta
    }
    pub(crate) fn timed_out(&self) -> bool {
        self.limits
            .time_limit
            .is_some_and(|t| self.start.elapsed().as_secs_f64() > t)
    }
}

/// Which limit stopped a run.
#[derive(Debug, Clone, PartialEq)]
pub enum Limit {
    Observations {
        max: u64,
    },
    Time {
        secs: f64,
        reps_done: u32,
        reps: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunError {
    pub message: String,
    pub line: Option<u32>,
    pub rep: u32,
    pub time: f64,
    /// Set when a resource limit, not the model, stopped the run.
    pub limit: Option<Limit>,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub unit: &'static str,
    pub reps: u32,
    pub seed: u64,
    pub length: Option<f64>,
    pub warmup: f64,
    pub events: u64,
    pub metrics: Vec<Metric>,
    pub warnings: Vec<Warning>,
    /// Metric name -> position in `metrics`.
    pub index: HashMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct Metric {
    pub name: String,
    pub per_rep: Vec<f64>,
    pub n: u32,
    pub mean: f64,
    pub half_width: Option<f64>,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub kind: &'static str,
    pub message: String,
    pub line: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct TraceOptions {
    pub seed: Option<u64>,
    pub rep: u32,
    pub limit: usize,
    pub from: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    pub time: f64,
    pub entity: u64,
    pub source: u16,
    pub line: u32,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MetricDiff {
    pub name: String,
    pub base: f64,
    pub other: f64,
    pub diff: f64,
    pub half_width: Option<f64>,
    pub distinguishable: bool,
    /// Replications where both scenarios have a value (the difference uses only these).
    pub n: u32,
}

impl Report {
    pub fn metric(&self, name: &str) -> Option<&Metric> {
        self.index.get(name).map(|&i| &self.metrics[i])
    }
}

fn spec(m: &Model) -> (u32, u64) {
    match &m.run {
        RunSpec::For { reps, seed, .. } | RunSpec::UntilDone { reps, seed } => (*reps, *seed),
    }
}

fn plain_error(message: String) -> RunError {
    RunError {
        message,
        line: None,
        rep: 0,
        time: 0.0,
        limit: None,
    }
}

fn to_error(sim: &sim::Sim, f: &sim::Fail, b: &Budget, done: &AtomicU32, reps: u32) -> RunError {
    let limit = f.limit.map(|l| match l {
        sim::Lim::Observations => Limit::Observations {
            max: b.limits.max_observations,
        },
        sim::Lim::Time => Limit::Time {
            secs: b.limits.time_limit.unwrap_or(0.0),
            reps_done: done.load(Ordering::Relaxed),
            reps,
        },
    });
    RunError {
        message: f.msg.clone(),
        line: f.line,
        rep: sim.rep(),
        time: sim.now(),
        limit,
    }
}

fn one_rep(
    m: &Model,
    layout: &report::Layout,
    rep: u32,
    seed: u64,
    b: &Budget,
    done: &AtomicU32,
    reps: u32,
) -> Result<sim::RepOut, RunError> {
    let mut s = sim::Sim::new(m, rep, seed, None, b);
    match s.run() {
        Ok(()) => {
            let out = s.collect(layout);
            done.fetch_add(1, Ordering::Relaxed);
            Ok(out)
        }
        Err(f) => Err(to_error(&s, &f, b, done, reps)),
    }
}

pub fn run(model: &Model, opts: &RunOptions) -> Result<Report, RunError> {
    run_with(model, opts, &Budget::new(Limits::default()))
}

pub fn run_with(model: &Model, opts: &RunOptions, budget: &Budget) -> Result<Report, RunError> {
    let (mreps, mseed) = spec(model);
    let reps = opts.reps.unwrap_or(mreps);
    let seed = opts.seed.unwrap_or(mseed);
    if reps == 0 {
        return Err(plain_error("reps must be at least 1".to_string()));
    }
    if reps > MAX_REPS {
        return Err(plain_error(format!(
            "reps is above the limit of {MAX_REPS}"
        )));
    }
    let done = AtomicU32::new(0);
    let layout = report::Layout::new(model);
    let threads = opts
        .threads
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .clamp(1, reps as usize);
    let next = AtomicU32::new(0);
    let min_fail = AtomicU32::new(u32::MAX);
    let worker = || {
        let mut out = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= reps || i > min_fail.load(Ordering::Relaxed) {
                break;
            }
            let r = one_rep(model, &layout, i, seed, budget, &done, reps);
            if r.is_err() {
                min_fail.fetch_min(i, Ordering::Relaxed);
            }
            out.push((i, r));
        }
        out
    };
    let mut all: Vec<(u32, Result<sim::RepOut, RunError>)> = if threads == 1 {
        worker()
    } else {
        std::thread::scope(|sc| {
            let hs: Vec<_> = (1..threads).map(|_| sc.spawn(worker)).collect();
            let mut all = worker();
            for h in hs {
                if let Ok(v) = h.join() {
                    all.extend(v);
                }
            }
            all
        })
    };
    all.sort_by_key(|(i, _)| *i);
    let mut outs = Vec::with_capacity(reps as usize);
    for (i, (idx, r)) in all.into_iter().enumerate() {
        if idx as usize != i {
            break;
        }
        outs.push(r?);
    }
    if outs.len() != reps as usize {
        return Err(RunError {
            rep: outs.len() as u32,
            ..plain_error("internal error: a replication did not finish".to_string())
        });
    }
    Ok(report::build(model, &layout, &outs, seed, reps))
}

pub fn trace(model: &Model, opts: &TraceOptions) -> Result<Vec<TraceEvent>, RunError> {
    trace_with(model, opts, &Budget::new(Limits::default()))
}

pub fn trace_with(
    model: &Model,
    opts: &TraceOptions,
    budget: &Budget,
) -> Result<Vec<TraceEvent>, RunError> {
    if opts.limit == 0 {
        return Ok(Vec::new());
    }
    let (_, mseed) = spec(model);
    let seed = opts.seed.unwrap_or(mseed);
    let mut s = sim::Sim::new(model, opts.rep, seed, Some((opts.limit, opts.from)), budget);
    match s.run() {
        Ok(()) => Ok(s.take_trace()),
        Err(f) => Err(to_error(&s, &f, budget, &AtomicU32::new(0), 1)),
    }
}
