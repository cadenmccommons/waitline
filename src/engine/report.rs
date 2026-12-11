//! Metric layout, aggregation across replications, warnings, and `compare`.

use super::sim::RepOut;
use super::stats::{mean_hw, t975};
use super::{Metric, MetricDiff, Report, Warning};
use crate::ir::*;
use std::collections::{BTreeMap, HashMap};

/// Metric names in report order, plus the per-source labels that get their own count.
pub struct Layout {
    pub names: Vec<String>,
    /// Per source: exit indexes reported as `S.left.LABEL` (empty when `done` is the only one reachable).
    pub reach: Vec<Vec<u16>>,
}

fn reachable_exits(m: &Model, entry: Pc) -> Vec<u16> {
    let mut seen = vec![false; m.code.len()];
    let mut exits = vec![false; m.exits.len()];
    let mut stack = vec![entry];
    while let Some(pc) = stack.pop() {
        let i = pc as usize;
        if i >= m.code.len() || seen[i] {
            continue;
        }
        seen[i] = true;
        match &m.code[i].op {
            Op::Seize { maxwait, .. } => {
                stack.push(pc + 1);
                if let Some(w) = maxwait {
                    stack.push(w.on_timeout);
                }
            }
            Op::Branch {
                arms, otherwise, ..
            } => {
                stack.extend(arms.iter().map(|a| a.1));
                if arms.last().is_none_or(|a| a.0 < 1.0) {
                    stack.push(*otherwise); // else the arms add up to 100% and it is never taken
                }
            }
            Op::JumpIfNot { target, .. } => {
                stack.push(pc + 1);
                stack.push(*target);
            }
            Op::Jump(t) => stack.push(*t),
            Op::Leave { exit } => {
                if let Some(x) = exits.get_mut(*exit as usize) {
                    *x = true;
                }
            }
            _ => stack.push(pc + 1),
        }
    }
    exits
        .iter()
        .enumerate()
        .filter(|(_, b)| **b)
        .map(|(i, _)| i as u16)
        .collect()
}

const OBS: [&str; 8] = ["count", "mean", "sd", "min", "max", "p50", "p90", "p99"];

impl Layout {
    pub fn new(m: &Model) -> Layout {
        let mut names = Vec::new();
        let mut reach = Vec::new();
        for s in &m.sources {
            let n = &s.name;
            names.push(format!("{n}.arrived"));
            names.push(format!("{n}.left"));
            let ex = reachable_exits(m, s.entry);
            let ex = if ex == [0] { Vec::new() } else { ex };
            for &x in &ex {
                names.push(format!("{n}.left.{}", m.exits[x as usize]));
            }
            reach.push(ex);
            names.push(format!("{n}.in_system_at_end"));
            names.push(format!("{n}.wip"));
            for o in OBS {
                names.push(format!("{n}.time_in_system.{o}"));
            }
        }
        for r in &m.resources {
            let n = &r.name;
            names.push(format!("{n}.utilization"));
            names.push(format!("{n}.queue_length.avg"));
            names.push(format!("{n}.queue_length.max"));
            for o in OBS {
                names.push(format!("{n}.wait.{o}"));
            }
            names.push(format!("{n}.served"));
            names.push(format!("{n}.reneged"));
        }
        for n in &m.records {
            for o in OBS {
                names.push(format!("{n}.{o}"));
            }
        }
        if matches!(m.run, RunSpec::UntilDone { .. }) {
            names.push("finish_time".to_string());
        }
        Layout { names, reach }
    }
}

pub fn build(m: &Model, layout: &Layout, reps: &[RepOut], seed: u64, nreps: u32) -> Report {
    let (length, warmup) = match &m.run {
        RunSpec::For { length, warmup, .. } => (Some(*length), *warmup),
        RunSpec::UntilDone { .. } => (None, 0.0),
    };
    let metrics: Vec<Metric> = layout
        .names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let per_rep: Vec<f64> = reps.iter().map(|r| r.values[i]).collect();
            let (n, mean, half_width) = mean_hw(&per_rep);
            let mut min = f64::NAN;
            let mut max = f64::NAN;
            for &x in per_rep.iter().filter(|x| !x.is_nan()) {
                min = if min.is_nan() { x } else { min.min(x) };
                max = if max.is_nan() { x } else { max.max(x) };
            }
            Metric {
                name: name.clone(),
                per_rep,
                n,
                mean,
                half_width,
                min,
                max,
            }
        })
        .collect();

    let mut warnings = Vec::new();
    let mut clamped: BTreeMap<u32, u64> = BTreeMap::new();
    let mut held: BTreeMap<u32, u64> = BTreeMap::new();
    for r in reps {
        for (l, c) in &r.clamped {
            *clamped.entry(*l).or_insert(0) += c;
        }
        for (l, c) in &r.held {
            *held.entry(*l).or_insert(0) += c;
        }
    }
    for (line, n) in clamped {
        warnings.push(Warning {
            kind: "clamped",
            message: format!("line {line}: {n} negative value(s) used as a wait were treated as 0"),
            line: Some(line),
        });
    }
    for (line, n) in held {
        warnings.push(Warning {
            kind: "held_at_leave",
            message: format!("line {line}: {n} entity(ies) left while holding units"),
            line: Some(line),
        });
    }
    for (ri, r) in m.resources.iter().enumerate() {
        let flagged = reps.iter().filter(|x| x.growing[ri]).count() as u64;
        if !reps.is_empty() && flagged * 10 >= reps.len() as u64 * 9 {
            warnings.push(Warning {
                kind: "growing_queue",
                message: format!(
                    "resource {}: the queue keeps growing and utilization is above 95%; \
                     the resource cannot keep up and averages depend on run length",
                    r.name
                ),
                line: Some(r.line),
            });
        }
    }
    for (ri, r) in m.resources.iter().enumerate() {
        let n: u64 = reps.iter().map(|x| x.stuck[ri]).sum();
        if n > 0 {
            warnings.push(Warning {
                kind: "stuck",
                message: format!(
                    "{n} {} still waiting for {} when nothing was left to happen",
                    if n == 1 {
                        "entity was"
                    } else {
                        "entities were"
                    },
                    r.name
                ),
                line: Some(r.line),
            });
        }
    }
    if nreps < 10 {
        warnings.push(Warning {
            kind: "few_reps",
            message: format!("only {nreps} replication(s); confidence intervals are unreliable"),
            line: None,
        });
    }
    let index = metrics
        .iter()
        .enumerate()
        .map(|(i, m): (usize, &Metric)| (m.name.clone(), i))
        .collect();
    Report {
        unit: m.unit.name(),
        reps: nreps,
        seed,
        length,
        warmup,
        events: reps.iter().map(|r| r.events).sum(),
        metrics,
        warnings,
        index,
    }
}

pub fn compare(base: &Report, other: &Report) -> Vec<MetricDiff> {
    if base.reps != other.reps {
        return Vec::new();
    }
    let by_name: HashMap<&str, &Metric> =
        other.metrics.iter().map(|m| (m.name.as_str(), m)).collect();
    let mut out = Vec::new();
    for b in &base.metrics {
        let Some(o) = by_name.get(b.name.as_str()) else {
            continue;
        };
        let pairs: Vec<(f64, f64)> = b
            .per_rep
            .iter()
            .zip(&o.per_rep)
            .filter(|(x, y)| !x.is_nan() && !y.is_nan())
            .map(|(x, y)| (*x, *y))
            .collect();
        let n = pairs.len();
        if n == 0 {
            continue;
        }
        let nf = n as f64;
        let bm = pairs.iter().map(|p| p.0).sum::<f64>() / nf;
        let om = pairs.iter().map(|p| p.1).sum::<f64>() / nf;
        let diff = pairs.iter().map(|p| p.1 - p.0).sum::<f64>() / nf;
        let half_width = if n >= 2 {
            let ss: f64 = pairs
                .iter()
                .map(|p| {
                    let d = p.1 - p.0 - diff;
                    d * d
                })
                .sum();
            Some(t975(n as u32 - 1) * libm::sqrt(ss / (nf - 1.0)) / libm::sqrt(nf))
        } else {
            None
        };
        out.push(MetricDiff {
            name: b.name.clone(),
            base: bm,
            other: om,
            diff,
            half_width,
            distinguishable: half_width.is_some_and(|h| diff.abs() > h),
            n: n as u32,
        });
    }
    out
}
