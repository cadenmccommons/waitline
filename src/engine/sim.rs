//! One replication: the event calendar, entities, resources and statistics.

use super::dist;
use super::report::Layout;
use super::rng::Xoshiro;
use super::stats::summarize;
use super::{Budget, TraceEvent};
use crate::ir::*;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

/// A resource limit (not the model) that stopped the run.
#[derive(Clone, Copy)]
pub enum Lim {
    Observations,
    Time,
}

pub struct Fail {
    pub msg: String,
    pub line: Option<u32>,
    pub limit: Option<Lim>,
}
pub type Res<T> = Result<T, Box<Fail>>;

fn fail<T>(msg: String) -> Res<T> {
    Err(Box::new(Fail {
        msg,
        line: None,
        limit: None,
    }))
}
fn dr(r: Result<f64, String>) -> Res<f64> {
    r.map_err(|msg| {
        Box::new(Fail {
            msg,
            line: None,
            limit: None,
        })
    })
}

const NONE: u32 = u32::MAX;
const MAX_SAME_TIME: u64 = 1_000_000;
const MAX_ENTITIES: u64 = 5_000_000;
/// Events between checks of the wall clock and the stored-value budget.
const CHECK_MASK: u64 = 0x1FFF;
const LOOP_MSG: &str =
    "more than 1,000,000 consecutive events without time advancing (a loop with no delay)";

const ARRIVAL: u8 = 0;
const RESUME: u8 = 1;
const TIMEOUT: u8 = 2;
const CAPACITY: u8 = 3;

#[derive(Clone, Copy)]
struct Event {
    time: f64,
    seq: u64,
    kind: u8,
    a: u32,
}
impl PartialEq for Event {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Event {}
impl PartialOrd for Event {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Event {
    #[inline]
    fn cmp(&self, o: &Self) -> Ordering {
        // reversed: BinaryHeap is a max-heap
        o.time.total_cmp(&self.time).then(o.seq.cmp(&self.seq))
    }
}

#[derive(Clone, Copy)]
struct QEntry {
    prio: f64,
    key: u64,
    seq: u64,
    ent: u32,
}
impl PartialEq for QEntry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for QEntry {}
impl PartialOrd for QEntry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for QEntry {
    #[inline]
    fn cmp(&self, o: &Self) -> Ordering {
        o.prio.total_cmp(&self.prio).then(o.key.cmp(&self.key))
    }
}

struct Entity {
    pc: u32,
    src: u16,
    id: u64,
    arrive: f64,
    /// Seq of the pending timeout event, 0 if none.
    timeout_seq: u64,
    /// Request id while queued, 0 otherwise.
    qseq: u64,
    req_res: u16,
    req_qty: u32,
    req_line: u32,
    timeout_pc: u32,
    q_enter: f64,
}

struct ResState {
    cap: u32,
    busy: u32,
    qlen: u32,
    heap: BinaryHeap<QEntry>,
    lifo: bool,
    busy_int: f64,
    cap_int: f64,
    q_int: f64,
    q_mid: f64,
    last: f64,
    q_max: u32,
    served: u64,
    reneged: u64,
    wait: Vec<f64>,
    sidx: usize,
    scycle: f64,
    sdone: bool,
}

struct SrcState {
    arrived: u64,
    left: u64,
    left_exit: Vec<u64>,
    tis: Vec<f64>,
    live: u32,
    wip_int: f64,
    last: f64,
    sched: u64,
}

struct Tracer {
    out: Vec<TraceEvent>,
    limit: usize,
    from: f64,
}

enum Flow {
    Goto(u32),
    Yield,
}

pub struct RepOut {
    pub values: Vec<f64>,
    pub events: u64,
    pub clamped: BTreeMap<u32, u64>,
    pub held: BTreeMap<u32, u64>,
    pub growing: Vec<bool>,
    /// Entities still waiting at the end of a `run until done` replication, per resource.
    pub stuck: Vec<u64>,
}

/// Accumulators of a `run until done` replication as of its last real event.
struct Snap {
    res: Vec<(f64, f64, f64)>,
    src: Vec<f64>,
}

pub struct Sim<'a> {
    m: &'a Model,
    budget: &'a Budget,
    /// Values this replication has added to the budget (given back on drop).
    charged: i64,
    /// `run until done`: accumulators at `last_event`, taken before the first capacity change
    /// after it (which integrates past the last real event).
    snap: Option<Box<Snap>>,
    rep: u32,
    rng: Vec<Xoshiro>,
    heap: BinaryHeap<Event>,
    seq: u64,
    req_counter: u64,
    now: f64,
    ents: Vec<Entity>,
    free: Vec<u32>,
    attrs: Vec<f64>,
    held: Vec<u32>,
    nattr: usize,
    nres: usize,
    res: Vec<ResState>,
    src: Vec<SrcState>,
    rec: Vec<Vec<f64>>,
    clamped: BTreeMap<u32, u64>,
    held_leave: BTreeMap<u32, u64>,
    events: u64,
    live_total: u64,
    pending_arr: u64,
    next_id: u64,
    same_time: u64,
    last_time: f64,
    length: f64,
    warmup: f64,
    warmed: bool,
    mid: f64,
    mid_done: bool,
    until_done: bool,
    trace: Option<Tracer>,
    stop: bool,
    /// Non-capacity events in the calendar (stale timeouts included).
    live_events: u64,
    /// Time of the last event that was not a capacity change.
    last_event: f64,
    /// Last time anything happened that could unblock an entity (non-capacity event or
    /// a change of a non-repeating schedule).
    quiet_since: f64,
    /// Longest repeat period of any capacity schedule, 0 if none repeats.
    max_period: f64,
}

fn table_at(t: &Table, time: f64) -> f64 {
    let tt = match t.period {
        Some(p) if p > 0.0 => libm::fmod(time, p),
        _ => time,
    };
    let i = t.points.partition_point(|p| p.0 <= tt);
    t.points[i.saturating_sub(1)].1
}

/// Time of the first table point after `time` (the start of the next period counts), if later.
fn next_point(t: &Table, time: f64) -> Option<f64> {
    let (base, tt) = match t.period {
        Some(p) if p > 0.0 => {
            let tt = libm::fmod(time, p);
            (time - tt, tt)
        }
        _ => (0.0, time),
    };
    let i = t.points.partition_point(|p| p.0 <= tt);
    let next = match (t.points.get(i), t.period) {
        (Some(p), _) => base + p.0,
        (None, Some(p)) => base + p,
        (None, None) => return None,
    };
    (next > time).then_some(next)
}

pub fn fnum(x: f64) -> String {
    if !x.is_finite() {
        return format!("{x}");
    }
    let mut s = format!("{x:.4}");
    if s.contains('.') {
        let t = s.trim_end_matches('0').trim_end_matches('.').len();
        s.truncate(t);
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

impl<'a> Sim<'a> {
    pub fn new(
        m: &'a Model,
        rep: u32,
        seed: u64,
        trace: Option<(usize, f64)>,
        budget: &'a Budget,
    ) -> Sim<'a> {
        let (length, warmup, until_done) = match &m.run {
            RunSpec::For { length, warmup, .. } => (*length, *warmup, false),
            RunSpec::UntilDone { .. } => (f64::INFINITY, 0.0, true),
        };
        let mid = if !until_done && length > warmup {
            warmup + (length - warmup) / 2.0
        } else {
            f64::INFINITY
        };
        let res = m
            .resources
            .iter()
            .map(|r| {
                let cap = match &r.capacity {
                    Capacity::Fixed(n) => *n,
                    Capacity::Schedule(t) => t.points[0].1.max(0.0) as u32,
                };
                ResState {
                    cap,
                    busy: 0,
                    qlen: 0,
                    heap: BinaryHeap::new(),
                    lifo: r.lifo,
                    busy_int: 0.0,
                    cap_int: 0.0,
                    q_int: 0.0,
                    q_mid: 0.0,
                    last: 0.0,
                    q_max: 0,
                    served: 0,
                    reneged: 0,
                    wait: Vec::new(),
                    sidx: 1,
                    scycle: 0.0,
                    sdone: false,
                }
            })
            .collect();
        let nex = m.exits.len().max(1);
        let src = m
            .sources
            .iter()
            .map(|_| SrcState {
                arrived: 0,
                left: 0,
                left_exit: vec![0; nex],
                tis: Vec::new(),
                live: 0,
                wip_int: 0.0,
                last: 0.0,
                sched: 0,
            })
            .collect();
        Sim {
            m,
            budget,
            charged: 0,
            snap: None,
            rep,
            rng: (0..m.sites.len() as u32)
                .map(|s| Xoshiro::for_site(seed, rep, s))
                .collect(),
            heap: BinaryHeap::new(),
            seq: 0,
            req_counter: 0,
            now: 0.0,
            ents: Vec::new(),
            free: Vec::new(),
            attrs: Vec::new(),
            held: Vec::new(),
            nattr: m.attrs.len(),
            nres: m.resources.len(),
            res,
            src,
            rec: vec![Vec::new(); m.records.len()],
            clamped: BTreeMap::new(),
            held_leave: BTreeMap::new(),
            events: 0,
            live_total: 0,
            pending_arr: 0,
            next_id: 1,
            same_time: 0,
            last_time: 0.0,
            length,
            warmup,
            warmed: warmup <= 0.0,
            mid,
            mid_done: false,
            until_done,
            trace: trace.map(|(limit, from)| Tracer {
                out: Vec::new(),
                limit,
                from,
            }),
            stop: false,
            live_events: 0,
            last_event: 0.0,
            quiet_since: 0.0,
            max_period: m
                .resources
                .iter()
                .filter_map(|r| match &r.capacity {
                    Capacity::Schedule(t) => t.period,
                    _ => None,
                })
                .fold(0.0, f64::max),
        }
    }

    pub fn take_trace(&mut self) -> Vec<TraceEvent> {
        self.trace.take().map(|t| t.out).unwrap_or_default()
    }

    // ---------------------------------------------------------------- trace

    /// True when the next trace event would be kept; callers build the text only then.
    #[inline]
    fn logging(&self) -> bool {
        self.trace
            .as_ref()
            .is_some_and(|t| t.out.len() < t.limit && self.now >= t.from)
    }

    fn tlog(&mut self, ent: u32, line: u32, what: String) {
        let (id, source) = if ent == NONE {
            (0, 0)
        } else {
            let e = &self.ents[ent as usize];
            (e.id, e.src)
        };
        let now = self.now;
        if let Some(t) = &mut self.trace
            && t.out.len() < t.limit
            && now >= t.from
        {
            t.out.push(TraceEvent {
                time: now,
                entity: id,
                source,
                line,
                what,
            });
            if t.out.len() >= t.limit {
                self.stop = true;
            }
        }
    }

    // ------------------------------------------------------------- calendar

    #[inline]
    fn push_event(&mut self, time: f64, kind: u8, a: u32) -> u64 {
        self.seq += 1;
        if kind != CAPACITY {
            self.live_events += 1;
        }
        self.heap.push(Event {
            time,
            seq: self.seq,
            kind,
            a,
        });
        self.seq
    }

    // ------------------------------------------------------- accumulators

    #[inline]
    fn touch_res(&mut self, r: usize) {
        let now = self.now;
        let rs = &mut self.res[r];
        let dt = now - rs.last;
        if dt > 0.0 {
            rs.busy_int += rs.busy.min(rs.cap) as f64 * dt;
            rs.cap_int += rs.cap as f64 * dt;
            rs.q_int += rs.qlen as f64 * dt;
        }
        rs.last = now;
    }

    #[inline]
    fn touch_src(&mut self, s: usize) {
        let now = self.now;
        let st = &mut self.src[s];
        let dt = now - st.last;
        if dt > 0.0 {
            st.wip_int += st.live as f64 * dt;
        }
        st.last = now;
    }

    fn advance(&mut self, t: f64) {
        self.now = t;
        for r in 0..self.res.len() {
            self.touch_res(r);
        }
        for s in 0..self.src.len() {
            self.touch_src(s);
        }
    }

    fn reset(&mut self) {
        for r in &mut self.res {
            r.busy_int = 0.0;
            r.cap_int = 0.0;
            r.q_int = 0.0;
            r.q_mid = 0.0;
            r.q_max = r.qlen;
            r.served = 0;
            r.reneged = 0;
            r.wait.clear();
        }
        for s in &mut self.src {
            s.arrived = 0;
            s.left = 0;
            s.left_exit.iter_mut().for_each(|x| *x = 0);
            s.tis.clear();
            s.wip_int = 0.0;
        }
        for v in &mut self.rec {
            v.clear();
        }
    }

    // ----------------------------------------------------------- expressions

    fn finite(&self, v: f64, what: &str) -> Res<f64> {
        if v.is_finite() {
            Ok(v + 0.0) // + 0.0 turns -0.0 into 0.0, which total_cmp would order first
        } else {
            fail(format!("{what} is not a finite number ({v})"))
        }
    }

    /// Finite and not negative; negatives are clamped to 0 and counted per line.
    fn clamp(&mut self, v: f64, line: u32, what: &str) -> Res<f64> {
        let v = self.finite(v, what)?;
        if v < 0.0 {
            *self.clamped.entry(line).or_insert(0) += 1;
            Ok(0.0)
        } else {
            Ok(v)
        }
    }

    fn eval(&mut self, e: &Expr, ent: u32) -> Res<f64> {
        Ok(match e {
            Expr::Num(v) => *v,
            Expr::Attr(a) => {
                if ent == NONE {
                    0.0
                } else {
                    self.attrs[ent as usize * self.nattr + *a as usize]
                }
            }
            Expr::Now => self.now,
            Expr::Age => {
                if ent == NONE {
                    0.0
                } else {
                    self.now - self.ents[ent as usize].arrive
                }
            }
            Expr::Queue(r) => self.res[*r as usize].qlen as f64,
            Expr::Busy(r) => self.res[*r as usize].busy as f64,
            Expr::Idle(r) => {
                let rs = &self.res[*r as usize];
                rs.cap.saturating_sub(rs.busy) as f64
            }
            Expr::CapacityOf(r) => self.res[*r as usize].cap as f64,
            Expr::Wip(s) => self.src[*s as usize].live as f64,
            Expr::Neg(x) => -self.eval(x, ent)?,
            Expr::Not(x) => (self.eval(x, ent)? == 0.0) as u8 as f64,
            Expr::Bin(op, a, b) => {
                let x = self.eval(a, ent)?;
                self.bin(*op, x, b, ent)?
            }
            Expr::Fold(first, rest) => {
                let mut x = self.eval(first, ent)?;
                for (op, b) in rest {
                    x = self.bin(*op, x, b, ent)?;
                }
                x
            }
            Expr::Call(f, args) => {
                if args.is_empty() {
                    return fail(format!("{f:?} needs at least one argument"));
                }
                let mut acc = self.eval(&args[0], ent)?;
                match f {
                    Func::Min | Func::Max => {
                        for a in &args[1..] {
                            let v = self.eval(a, ent)?;
                            if v.is_nan() || acc.is_nan() {
                                acc = f64::NAN;
                            } else if matches!(f, Func::Min) {
                                acc = acc.min(v);
                            } else {
                                acc = acc.max(v);
                            }
                        }
                        acc
                    }
                    Func::Abs => libm::fabs(acc),
                    Func::Floor => libm::floor(acc),
                    Func::Ceil => libm::ceil(acc),
                    Func::Round => libm::round(acc),
                }
            }
            Expr::Draw { site, dist } => self.draw(*site as usize, dist, ent)?,
        })
    }

    /// `x op b`, with `b` evaluated only when the operator needs it.
    #[inline(always)]
    fn bin(&mut self, op: BinOp, x: f64, b: &Expr, ent: u32) -> Res<f64> {
        Ok(match op {
            BinOp::And => {
                if x == 0.0 {
                    0.0
                } else {
                    (self.eval(b, ent)? != 0.0) as u8 as f64
                }
            }
            BinOp::Or => {
                if x != 0.0 {
                    1.0
                } else {
                    (self.eval(b, ent)? != 0.0) as u8 as f64
                }
            }
            _ => {
                let y = self.eval(b, ent)?;
                match op {
                    BinOp::Add => x + y,
                    BinOp::Sub => x - y,
                    BinOp::Mul => x * y,
                    BinOp::Div => {
                        if y == 0.0 {
                            return fail("division by zero".to_string());
                        }
                        x / y
                    }
                    BinOp::Rem => {
                        if y == 0.0 {
                            return fail("remainder by zero".to_string());
                        }
                        libm::fmod(x, y)
                    }
                    BinOp::Lt => (x < y) as u8 as f64,
                    BinOp::Le => (x <= y) as u8 as f64,
                    BinOp::Gt => (x > y) as u8 as f64,
                    BinOp::Ge => (x >= y) as u8 as f64,
                    BinOp::Eq => (x == y) as u8 as f64,
                    BinOp::Ne => (x != y) as u8 as f64,
                    BinOp::And | BinOp::Or => unreachable_zero(),
                }
            }
        })
    }

    fn draw(&mut self, site: usize, d: &Dist, ent: u32) -> Res<f64> {
        match d {
            Dist::Exp { mean } => {
                let a = self.eval(mean, ent)?;
                dr(dist::exp(&mut self.rng[site], a))
            }
            Dist::Uniform { lo, hi } => {
                let (a, b) = (self.eval(lo, ent)?, self.eval(hi, ent)?);
                dr(dist::uniform(&mut self.rng[site], a, b))
            }
            Dist::Tri { lo, mode, hi } => {
                let (a, b, c) = (
                    self.eval(lo, ent)?,
                    self.eval(mode, ent)?,
                    self.eval(hi, ent)?,
                );
                dr(dist::tri(&mut self.rng[site], a, b, c))
            }
            Dist::Normal { mean, sd } => {
                let (a, b) = (self.eval(mean, ent)?, self.eval(sd, ent)?);
                dr(dist::normal(&mut self.rng[site], a, b))
            }
            Dist::Lognormal { mean, sd } => {
                let (a, b) = (self.eval(mean, ent)?, self.eval(sd, ent)?);
                dr(dist::lognormal(&mut self.rng[site], a, b))
            }
            Dist::Erlang { mean, k } => {
                let (a, b) = (self.eval(mean, ent)?, self.eval(k, ent)?);
                dr(dist::erlang(&mut self.rng[site], a, b))
            }
            Dist::Gamma { shape, scale } => {
                let (a, b) = (self.eval(shape, ent)?, self.eval(scale, ent)?);
                dr(dist::gamma(&mut self.rng[site], a, b))
            }
            Dist::Weibull { shape, scale } => {
                let (a, b) = (self.eval(shape, ent)?, self.eval(scale, ent)?);
                dr(dist::weibull(&mut self.rng[site], a, b))
            }
            Dist::Pick { values, weights } => {
                if values.is_empty() {
                    return fail("pick: no values".to_string());
                }
                let i = dist::pick_index(&mut self.rng[site], weights).min(values.len() - 1);
                self.eval(&values[i], ent)
            }
        }
    }

    // ------------------------------------------------------------ arrivals

    fn rate_next(&mut self, s: usize, mut t: f64) -> Option<f64> {
        let m = self.m;
        let src = &m.sources[s];
        let Arrivals::Rate { table, site } = &src.arrivals else {
            return None;
        };
        let lmax = table.points.iter().fold(0.0f64, |a, p| a.max(p.1));
        if lmax.is_nan() || lmax <= 0.0 || !lmax.is_finite() {
            return None;
        }
        let (last_t, last_r) = table.points[table.points.len() - 1];
        let until = src.until.unwrap_or(f64::INFINITY);
        loop {
            if table.period.is_none() && t >= last_t && last_r <= 0.0 {
                return None;
            }
            // In a zero-rate stretch jump to its end instead of drawing candidates through it
            // (measured: a 1e9-long zero stretch cost 1e9 * lmax draws). Tables without a zero
            // stretch never take this branch, so their draws are unchanged.
            if table_at(table, t) <= 0.0
                && let Some(next) = next_point(table, t)
            {
                if next > until || next >= self.length {
                    return None;
                }
                t = next;
                continue;
            }
            let rng = &mut self.rng[*site as usize];
            t += -libm::log(1.0 - rng.uniform()) / lmax;
            let u2 = rng.uniform();
            if t > until || t >= self.length {
                return None;
            }
            if u2 * lmax < table_at(table, t) {
                return Some(t);
            }
        }
    }

    /// Schedule the next arrival of source `s` after `from` (or the first one if `first`).
    fn schedule_arrival(&mut self, s: usize, from: f64, first: bool) -> Res<()> {
        let m = self.m;
        let src = &m.sources[s];
        if let Some(l) = src.limit
            && self.src[s].sched >= l
        {
            return Ok(());
        }
        let t = match &src.arrivals {
            Arrivals::Every { gap, first: f } => {
                let g = match (first, f) {
                    (true, Some(fe)) => {
                        let v = self.eval(fe, NONE)?;
                        self.clamp(v, src.line, "first arrival time")?
                    }
                    _ => {
                        let v = self.eval(gap, NONE)?;
                        self.clamp(v, src.line, "arrival gap")?
                    }
                };
                if first && f.is_some() { g } else { from + g }
            }
            Arrivals::Rate { .. } => match self.rate_next(s, from) {
                Some(t) => t,
                None => return Ok(()),
            },
        };
        if t > src.until.unwrap_or(f64::INFINITY) || t >= self.length {
            return Ok(());
        }
        self.src[s].sched += 1;
        self.pending_arr += 1;
        self.push_event(t, ARRIVAL, s as u32);
        Ok(())
    }

    fn arrive(&mut self, s: usize) -> Res<()> {
        self.pending_arr -= 1;
        let line = self.m.sources[s].line;
        let now = self.now;
        self.schedule_arrival(s, now, false).map_err(|mut f| {
            f.line.get_or_insert(line);
            f
        })?;
        if self.live_total >= MAX_ENTITIES {
            return Err(Box::new(Fail {
                msg: "more than 5,000,000 entities in the system at once (an overloaded model)"
                    .to_string(),
                line: Some(line),
                limit: None,
            }));
        }
        let id = self.next_id;
        self.next_id += 1;
        let e = if let Some(i) = self.free.pop() {
            i
        } else {
            self.ents.push(Entity {
                pc: 0,
                src: 0,
                id: 0,
                arrive: 0.0,
                timeout_seq: 0,
                qseq: 0,
                req_res: 0,
                req_qty: 0,
                req_line: 0,
                timeout_pc: 0,
                q_enter: 0.0,
            });
            self.attrs.resize(self.attrs.len() + self.nattr, 0.0);
            self.held.resize(self.held.len() + self.nres, 0);
            (self.ents.len() - 1) as u32
        };
        let eu = e as usize;
        self.attrs[eu * self.nattr..(eu + 1) * self.nattr].fill(0.0);
        debug_assert!(
            self.held[eu * self.nres..(eu + 1) * self.nres]
                .iter()
                .all(|&h| h == 0)
        );
        self.held[eu * self.nres..(eu + 1) * self.nres].fill(0);
        let ent = &mut self.ents[e as usize];
        ent.src = s as u16;
        ent.id = id;
        ent.arrive = now;
        ent.timeout_seq = 0;
        ent.qseq = 0;
        self.touch_src(s);
        self.src[s].live += 1;
        self.src[s].arrived += 1;
        self.live_total += 1;
        if self.logging() {
            self.tlog(e, line, "arrive".to_string());
        }
        let entry = self.m.sources[s].entry;
        self.run_entity(e, entry)
    }

    // ------------------------------------------------------------ entities

    fn run_entity(&mut self, e: u32, mut pc: u32) -> Res<()> {
        let m = self.m;
        let mut steps = 0u32;
        loop {
            steps += 1;
            if steps > MAX_SAME_TIME as u32 {
                return fail(LOOP_MSG.to_string());
            }
            let Some(ins) = m.code.get(pc as usize) else {
                return fail("control ran off the end of the code".to_string());
            };
            match self.exec(e, pc, &ins.op, ins.line) {
                Ok(Flow::Goto(p)) => pc = p,
                Ok(Flow::Yield) => return Ok(()),
                Err(mut f) => {
                    f.line.get_or_insert(ins.line);
                    return Err(f);
                }
            }
        }
    }

    fn exec(&mut self, e: u32, pc: u32, op: &Op, line: u32) -> Res<Flow> {
        let m = self.m;
        let eu = e as usize;
        match op {
            Op::Seize {
                res,
                qty,
                priority,
                maxwait,
            } => {
                let r = *res as usize;
                let pv = self.eval(priority, e)?;
                let prio = self.finite(pv, "priority")?;
                let mw = match maxwait {
                    Some(mw) => {
                        let v = self.eval(&mw.wait, e)?;
                        Some(self.clamp(v, line, "maxwait")?)
                    }
                    None => None,
                };
                let rs = &self.res[r];
                if rs.qlen == 0 && (rs.busy as u64 + *qty as u64) <= rs.cap as u64 {
                    self.touch_res(r);
                    let rs = &mut self.res[r];
                    rs.busy += qty;
                    rs.served += 1;
                    rs.wait.push(0.0);
                    self.held[eu * self.nres + r] += qty;
                    if self.logging() {
                        let rs = &self.res[r];
                        let w = format!(
                            "seize {} (granted, {} of {} busy)",
                            m.resources[r].name, rs.busy, rs.cap
                        );
                        self.tlog(e, line, w);
                    }
                    return Ok(Flow::Goto(pc + 1));
                }
                // queue it
                self.req_counter += 1;
                let id = self.req_counter;
                let now = self.now;
                {
                    let ent = &mut self.ents[eu];
                    ent.qseq = id;
                    ent.req_res = *res;
                    ent.req_qty = *qty;
                    ent.req_line = line;
                    ent.q_enter = now;
                    ent.pc = pc + 1;
                    ent.timeout_pc = maxwait.as_ref().map_or(0, |w| w.on_timeout);
                }
                self.touch_res(r);
                let rs = &mut self.res[r];
                rs.qlen += 1;
                let key = if rs.lifo { u64::MAX - id } else { id };
                let entry = QEntry {
                    prio,
                    key,
                    seq: id,
                    ent: e,
                };
                if self.logging() {
                    let rs = &self.res[r];
                    let ahead = rs
                        .heap
                        .iter()
                        .filter(|q| self.ents[q.ent as usize].qseq == q.seq && *q > &entry)
                        .count();
                    let w = format!(
                        "seize {} (queued, position {})",
                        m.resources[r].name,
                        ahead + 1
                    );
                    self.tlog(e, line, w);
                }
                self.res[r].heap.push(entry);
                self.serve(r);
                if self.ents[eu].qseq == 0 {
                    return Ok(Flow::Yield); // granted at once by priority; resume is scheduled
                }
                match mw {
                    Some(w) if w <= 0.0 => {
                        self.dequeue(e, r);
                        self.serve(r);
                        self.res[r].reneged += 1;
                        if self.logging() {
                            let w = format!("gave up waiting for {} after 0", m.resources[r].name);
                            self.tlog(e, line, w);
                        }
                        Ok(Flow::Goto(self.ents[eu].timeout_pc))
                    }
                    Some(w) => {
                        let rs = &mut self.res[r];
                        rs.q_max = rs.q_max.max(rs.qlen);
                        let s = self.push_event(now + w, TIMEOUT, e);
                        self.ents[eu].timeout_seq = s;
                        Ok(Flow::Yield)
                    }
                    None => {
                        let rs = &mut self.res[r];
                        rs.q_max = rs.q_max.max(rs.qlen);
                        Ok(Flow::Yield)
                    }
                }
            }
            Op::Delay(x) => {
                let v = self.eval(x, e)?;
                let d = self.clamp(v, line, "delay")?;
                if self.logging() {
                    self.tlog(e, line, format!("delay {}", fnum(d)));
                }
                self.ents[eu].pc = pc + 1;
                self.push_event(self.now + d, RESUME, e);
                Ok(Flow::Yield)
            }
            Op::Release { res, qty } => {
                let r = *res as usize;
                let h = self.held[eu * self.nres + r];
                if h < *qty {
                    return fail(format!(
                        "release {} {}: the entity holds only {}",
                        m.resources[r].name, qty, h
                    ));
                }
                self.touch_res(r);
                self.held[eu * self.nres + r] = h - qty;
                self.res[r].busy -= qty;
                if self.logging() {
                    self.tlog(e, line, format!("release {}", m.resources[r].name));
                }
                self.serve(r);
                Ok(Flow::Goto(pc + 1))
            }
            Op::Set { attr, value } => {
                let v = self.eval(value, e)?;
                let v = self.finite(v, "attribute value")?;
                self.attrs[eu * self.nattr + *attr as usize] = v;
                if self.logging() {
                    let w = format!("set {} = {}", m.attrs[*attr as usize], fnum(v));
                    self.tlog(e, line, w);
                }
                Ok(Flow::Goto(pc + 1))
            }
            Op::Record { record, value } => {
                let v = self.eval(value, e)?;
                let v = self.finite(v, "recorded value")?;
                let rec = &mut self.rec[*record as usize];
                rec.push(v);
                if rec.len() as u64 & CHECK_MASK == 0 {
                    self.account()?; // a loop that records many values inside one event
                }
                if self.logging() {
                    let w = format!("record {} = {}", m.records[*record as usize], fnum(v));
                    self.tlog(e, line, w);
                }
                Ok(Flow::Goto(pc + 1))
            }
            Op::Branch {
                site,
                arms,
                otherwise,
            } => {
                let u = self.rng[*site as usize].uniform();
                let mut target = *otherwise;
                for (p, t) in arms {
                    // `p` is cumulative (see ir.rs).
                    if u < *p {
                        target = *t;
                        break;
                    }
                }
                if self.logging() {
                    let tl = m.code.get(target as usize).map_or(0, |i| i.line);
                    self.tlog(e, line, format!("branch -> line {tl}"));
                }
                Ok(Flow::Goto(target))
            }
            Op::JumpIfNot { cond, target } => {
                let c = self.eval(cond, e)?;
                Ok(Flow::Goto(if c == 0.0 { *target } else { pc + 1 }))
            }
            Op::Jump(t) => Ok(Flow::Goto(*t)),
            Op::Leave { exit } => {
                let mut any = false;
                for r in 0..self.nres {
                    let h = self.held[eu * self.nres + r];
                    if h > 0 {
                        self.touch_res(r);
                        self.held[eu * self.nres + r] = 0;
                        self.res[r].busy -= h;
                        any = true;
                    }
                }
                if any {
                    *self.held_leave.entry(line).or_insert(0) += 1;
                }
                if self.logging() {
                    let w = format!("leave {}", m.exits[*exit as usize]);
                    self.tlog(e, line, w);
                }
                let s = self.ents[eu].src as usize;
                self.touch_src(s);
                let tis = self.now - self.ents[eu].arrive;
                let st = &mut self.src[s];
                st.live -= 1;
                st.left += 1;
                st.left_exit[*exit as usize] += 1;
                st.tis.push(tis);
                self.live_total -= 1;
                self.free.push(e);
                if any {
                    for r in 0..self.nres {
                        self.serve(r);
                    }
                }
                Ok(Flow::Yield)
            }
        }
    }

    /// Remove queued entity `e` from resource `r`'s queue (lazy: the heap entry goes stale).
    fn dequeue(&mut self, e: u32, r: usize) {
        self.touch_res(r);
        let ent = &mut self.ents[e as usize];
        ent.qseq = 0;
        ent.timeout_seq = 0;
        self.res[r].qlen -= 1;
    }

    /// Grant the head of the queue for as long as its request fits.
    fn serve(&mut self, r: usize) {
        loop {
            let head = loop {
                match self.res[r].heap.peek() {
                    None => return,
                    Some(h) => {
                        if self.ents[h.ent as usize].qseq != h.seq {
                            self.res[r].heap.pop();
                        } else {
                            break *h;
                        }
                    }
                }
            };
            let e = head.ent as usize;
            let qty = self.ents[e].req_qty;
            let rs = &self.res[r];
            if rs.busy as u64 + qty as u64 > rs.cap as u64 {
                return;
            }
            self.res[r].heap.pop();
            self.touch_res(r);
            let now = self.now;
            let (q_enter, line) = (self.ents[e].q_enter, self.ents[e].req_line);
            self.ents[e].qseq = 0;
            if std::mem::take(&mut self.ents[e].timeout_seq) != 0 {
                self.live_events -= 1; // its timeout event is now stale
            }
            let rs = &mut self.res[r];
            rs.busy += qty;
            rs.qlen -= 1;
            rs.served += 1;
            rs.wait.push(now - q_enter);
            self.held[e * self.nres + r] += qty;
            if self.logging() {
                let w = format!(
                    "granted {} after {}",
                    self.m.resources[r].name,
                    fnum(now - q_enter)
                );
                self.tlog(head.ent, line, w);
            }
            self.push_event(now, RESUME, head.ent);
        }
    }

    /// Returns false when the timeout was stale (the entity was granted first).
    fn timeout(&mut self, e: u32, seq: u64) -> Res<bool> {
        let eu = e as usize;
        if self.ents[eu].timeout_seq != seq {
            return Ok(false);
        }
        let r = self.ents[eu].req_res as usize;
        let (q_enter, line, pc) = (
            self.ents[eu].q_enter,
            self.ents[eu].req_line,
            self.ents[eu].timeout_pc,
        );
        self.dequeue(e, r);
        self.res[r].reneged += 1;
        if self.logging() {
            let w = format!(
                "gave up waiting for {} after {}",
                self.m.resources[r].name,
                fnum(self.now - q_enter)
            );
            self.tlog(e, line, w);
        }
        self.serve(r);
        self.run_entity(e, pc)?;
        Ok(true)
    }

    fn capacity_event(&mut self, r: usize) {
        let m = self.m;
        let Capacity::Schedule(t) = &m.resources[r].capacity else {
            return;
        };
        if self.until_done && self.snap.is_none() {
            self.take_snap();
        }
        self.touch_res(r);
        let old = self.res[r].cap;
        let new = t.points[self.res[r].sidx].1.max(0.0) as u32;
        self.res[r].cap = new;
        if self.logging() {
            let w = format!("capacity {} {} -> {}", m.resources[r].name, old, new);
            self.tlog(NONE, m.resources[r].line, w);
        }
        if t.period.is_none() {
            self.quiet_since = self.now;
        }
        self.advance_sched(r);
        self.serve(r);
    }

    /// Consume the schedule point at `sidx` and queue the next change.
    fn advance_sched(&mut self, r: usize) {
        let m = self.m;
        let Capacity::Schedule(t) = &m.resources[r].capacity else {
            return;
        };
        let rs = &mut self.res[r];
        rs.sidx += 1;
        if rs.sidx >= t.points.len() {
            if t.period.is_some() {
                rs.sidx = 0;
                rs.scycle += 1.0;
            } else {
                rs.sdone = true;
            }
        }
        if rs.sdone {
            return;
        }
        let when = rs.scycle * t.period.unwrap_or(0.0) + t.points[rs.sidx].0;
        if when < self.length {
            self.push_event(when, CAPACITY, r as u32);
        }
    }

    // ----------------------------------------------------------------- run

    pub fn run(&mut self) -> Result<(), Box<Fail>> {
        let m = self.m;
        for r in 0..self.res.len() {
            if let Capacity::Schedule(t) = &m.resources[r].capacity {
                // sidx is 1 here; wrap handling as after a consumed point
                self.res[r].sidx = 0;
                let _ = t;
                self.advance_sched(r);
            }
        }
        for s in 0..self.src.len() {
            let line = m.sources[s].line;
            self.schedule_arrival(s, 0.0, true).map_err(|mut f| {
                f.line.get_or_insert(line);
                f
            })?;
        }
        while !self.stop {
            let Some(&ev) = self.heap.peek() else { break };
            if ev.time >= self.length {
                break;
            }
            if self.until_done && self.pending_arr == 0 && self.settled(ev.time) {
                break;
            }
            self.heap.pop();
            // A granted request's timeout stopped counting as live when it was granted.
            if ev.kind != CAPACITY
                && !(ev.kind == TIMEOUT && self.ents[ev.a as usize].timeout_seq != ev.seq)
            {
                self.live_events -= 1;
            }
            self.events += 1;
            if self.events & CHECK_MASK == 0 {
                self.checkpoint()?;
            }
            if !self.warmed && ev.time >= self.warmup {
                self.advance(self.warmup);
                self.reset();
                self.warmed = true;
            }
            if !self.mid_done && ev.time >= self.mid {
                self.snapshot_mid();
            }
            if ev.time > self.last_time {
                self.same_time = 0;
                self.last_time = ev.time;
            } else {
                self.same_time += 1;
                if self.same_time > MAX_SAME_TIME {
                    self.now = ev.time;
                    return fail(LOOP_MSG.to_string());
                }
            }
            self.now = ev.time;
            // A stale timeout or a capacity change is not something that happened to an entity.
            let real = match ev.kind {
                ARRIVAL => {
                    self.arrive(ev.a as usize)?;
                    true
                }
                RESUME => {
                    let pc = self.ents[ev.a as usize].pc;
                    self.run_entity(ev.a, pc)?;
                    true
                }
                TIMEOUT => self.timeout(ev.a, ev.seq)?,
                _ => {
                    self.capacity_event(ev.a as usize);
                    false
                }
            };
            if real {
                self.last_event = ev.time;
                self.quiet_since = ev.time;
                if self.snap.is_some() {
                    self.snap = None;
                }
            }
        }
        self.account()?;
        // finish
        let end = if self.stop {
            self.now
        } else if self.until_done {
            self.last_event // statistics stop at finish_time, not at a trailing capacity change
        } else {
            self.length
        };
        if !self.stop {
            if !self.warmed {
                self.advance(self.warmup.min(end));
                self.reset();
                self.warmed = true;
            }
            if !self.mid_done && self.mid.is_finite() {
                self.snapshot_mid();
            }
            self.advance(end);
            if let Some(sn) = self.snap.take() {
                for (rs, v) in self.res.iter_mut().zip(&sn.res) {
                    (rs.busy_int, rs.cap_int, rs.q_int) = *v;
                }
                for (st, v) in self.src.iter_mut().zip(&sn.src) {
                    st.wip_int = *v;
                }
            }
        }
        Ok(())
    }

    /// Accumulators as they stood at `last_event` (nothing but capacity changes happened since).
    fn take_snap(&mut self) {
        let t = self.last_event;
        let res = self
            .res
            .iter()
            .map(|r| {
                let dt = (t - r.last).max(0.0);
                (
                    r.busy_int + r.busy.min(r.cap) as f64 * dt,
                    r.cap_int + r.cap as f64 * dt,
                    r.q_int + r.qlen as f64 * dt,
                )
            })
            .collect();
        let src = self
            .src
            .iter()
            .map(|s| s.wip_int + s.live as f64 * (t - s.last).max(0.0))
            .collect();
        self.snap = Some(Box::new(Snap { res, src }));
    }

    /// Every `CHECK_MASK + 1` events: the wall-clock limit and the stored-value budget.
    fn checkpoint(&mut self) -> Res<()> {
        if self.budget.timed_out() {
            return Err(Box::new(Fail {
                msg: "the time limit ran out".to_string(),
                line: None,
                limit: Some(Lim::Time),
            }));
        }
        self.account()
    }

    /// Charge the values this replication holds (observations, entity slots, calendar and queue
    /// entries, trace lines) to the shared budget; fails when the budget is spent.
    fn account(&mut self) -> Res<()> {
        let mut total = self.heap.len() as i64 * 4;
        total += self
            .res
            .iter()
            .map(|r| r.wait.len() + 4 * r.heap.len())
            .sum::<usize>() as i64;
        total += self.src.iter().map(|s| s.tis.len()).sum::<usize>() as i64;
        total += self.rec.iter().map(Vec::len).sum::<usize>() as i64;
        total += self.ents.len() as i64 * (8 + self.nattr as i64 + (self.nres as i64 + 1) / 2);
        if let Some(t) = &self.trace {
            total += t.out.len() as i64 * 16;
        }
        let used = self.budget.add(total - self.charged);
        self.charged = total;
        if used > self.budget.max() {
            return Err(Box::new(Fail {
                msg: "too many values stored at once (observations, entities and queued events)"
                    .to_string(),
                line: None,
                limit: Some(Lim::Observations),
            }));
        }
        Ok(())
    }

    /// `run until done` with no arrivals pending: nothing is left to happen when no
    /// entities remain, or when only capacity changes are left and a full period of the
    /// longest repeating schedule has passed since anything else happened.
    fn settled(&self, next: f64) -> bool {
        if self.live_total == 0 {
            return true;
        }
        self.live_events == 0
            && self.max_period > 0.0
            && next > self.quiet_since + self.max_period
            && self
                .m
                .resources
                .iter()
                .zip(&self.res)
                .all(|(r, rs)| match &r.capacity {
                    Capacity::Schedule(t) => t.period.is_some() || rs.sdone,
                    _ => true,
                })
    }

    fn snapshot_mid(&mut self) {
        self.advance(self.mid);
        for r in &mut self.res {
            r.q_mid = r.q_int;
        }
        self.mid_done = true;
    }

    // ------------------------------------------------------------- results

    pub fn collect(&mut self, layout: &Layout) -> RepOut {
        let m = self.m;
        let end = self.now;
        let dur = end - self.warmup;
        let dur = if dur > 0.0 { dur } else { f64::NAN };
        let mut v: Vec<f64> = Vec::with_capacity(layout.names.len());
        for (s, st) in self.src.iter_mut().enumerate() {
            v.push(st.arrived as f64);
            v.push(st.left as f64);
            for &x in &layout.reach[s] {
                v.push(st.left_exit[x as usize] as f64);
            }
            v.push(st.live as f64);
            v.push(st.wip_int / dur);
            v.extend_from_slice(&summarize(&mut st.tis));
        }
        let mut growing = Vec::with_capacity(self.res.len());
        for rs in self.res.iter_mut() {
            let util = rs.busy_int / rs.cap_int;
            v.push(util);
            v.push(rs.q_int / dur);
            v.push(rs.q_max as f64);
            v.extend_from_slice(&summarize(&mut rs.wait));
            v.push(rs.served as f64);
            v.push(rs.reneged as f64);
            let (d1, d2) = (self.mid - self.warmup, self.length - self.mid);
            let g = self.mid.is_finite() && d1 > 0.0 && d2 > 0.0 && util > 0.95 && {
                let first = rs.q_mid / d1;
                let second = (rs.q_int - rs.q_mid) / d2;
                second > 1.5 * first
            };
            growing.push(g);
        }
        for r in self.rec.iter_mut() {
            v.extend_from_slice(&summarize(r));
        }
        if self.until_done {
            v.push(self.last_event);
        }
        debug_assert_eq!(v.len(), layout.names.len());
        let _ = m;
        RepOut {
            values: v,
            events: self.events,
            clamped: std::mem::take(&mut self.clamped),
            held: std::mem::take(&mut self.held_leave),
            growing,
            stuck: self
                .res
                .iter()
                .map(|r| if self.until_done { r.qlen as u64 } else { 0 })
                .collect(),
        }
    }

    pub fn rep(&self) -> u32 {
        self.rep
    }
    pub fn now(&self) -> f64 {
        self.now
    }
}

#[cold]
fn unreachable_zero() -> f64 {
    0.0
}

impl Drop for Sim<'_> {
    fn drop(&mut self) {
        self.budget.add(-self.charged);
    }
}
