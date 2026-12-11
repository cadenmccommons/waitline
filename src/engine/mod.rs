//! The simulation engine: `Model` in, statistics out. Semantics: docs/semantics.md.

mod dist;
mod report;
mod rng;
mod sim;
mod stats;

use crate::ir::*;
use std::sync::atomic::{AtomicU32, Ordering};

pub use report::compare;
pub use stats::{percentile_sorted, t975};

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub reps: Option<u32>,
    pub seed: Option<u64>,
    pub threads: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunError {
    pub message: String,
    pub line: Option<u32>,
    pub rep: u32,
    pub time: f64,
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
}

impl Report {
    pub fn metric(&self, name: &str) -> Option<&Metric> {
        self.metrics.iter().find(|m| m.name == name)
    }
}

fn spec(m: &Model) -> (u32, u64) {
    match &m.run {
        RunSpec::For { reps, seed, .. } | RunSpec::UntilDone { reps, seed } => (*reps, *seed),
    }
}

fn to_error(sim: &sim::Sim, f: &sim::Fail) -> RunError {
    RunError {
        message: f.msg.clone(),
        line: f.line,
        rep: sim.rep(),
        time: sim.now(),
    }
}

fn one_rep(
    m: &Model,
    layout: &report::Layout,
    rep: u32,
    seed: u64,
) -> Result<sim::RepOut, RunError> {
    let mut s = sim::Sim::new(m, rep, seed, None);
    match s.run() {
        Ok(()) => Ok(s.collect(layout)),
        Err(f) => Err(to_error(&s, &f)),
    }
}

pub fn run(model: &Model, opts: &RunOptions) -> Result<Report, RunError> {
    let (mreps, mseed) = spec(model);
    let reps = opts.reps.unwrap_or(mreps);
    let seed = opts.seed.unwrap_or(mseed);
    if reps == 0 {
        return Err(RunError {
            message: "reps must be at least 1".to_string(),
            line: None,
            rep: 0,
            time: 0.0,
        });
    }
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
            let r = one_rep(model, &layout, i, seed);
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
            message: "internal error: a replication did not finish".to_string(),
            line: None,
            rep: outs.len() as u32,
            time: 0.0,
        });
    }
    Ok(report::build(model, &layout, &outs, seed, reps))
}

pub fn trace(model: &Model, opts: &TraceOptions) -> Result<Vec<TraceEvent>, RunError> {
    if opts.limit == 0 {
        return Ok(Vec::new());
    }
    let (_, mseed) = spec(model);
    let seed = opts.seed.unwrap_or(mseed);
    let mut s = sim::Sim::new(model, opts.rep, seed, Some((opts.limit, opts.from)));
    match s.run() {
        Ok(()) => Ok(s.take_trace()),
        Err(f) => Err(to_error(&s, &f)),
    }
}
