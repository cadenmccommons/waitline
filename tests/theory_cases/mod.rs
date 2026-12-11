//! Queueing-theory cases shared by `tests/theory.rs` and `examples/theory_table.rs`.
//! Each case writes a model in the waitline language, runs it, and compares named
//! metrics with closed-form results computed here.
#![allow(dead_code)]

use waitline::engine::{self, Metric, Report, RunOptions, t975};
use waitline::lang;

pub struct Row {
    pub case: String,
    pub metric: String,
    pub theory: f64,
    pub sim: f64,
    pub hw: f64,
    pub dev_se: f64,
    pub pass: bool,
    pub rule: &'static str,
}

#[derive(Clone, Copy)]
pub struct Est {
    pub mean: f64,
    pub hw: f64,
    pub se: f64,
}

#[derive(Clone, Copy)]
enum Tol {
    /// |sim - theory| <= 2 hw and hw <= 2% of theory.
    Rel,
    /// |sim - theory| <= 2 hw and hw <= 0.005 (probabilities and fractions).
    Abs,
    /// Deterministic case: equal to 1e-9.
    Exact,
}

pub fn compile_run(src: &str, seed: Option<u64>) -> Report {
    let (model, _w) = lang::compile(src, &[])
        .unwrap_or_else(|d| panic!("{}\n{}", lang::render(&d, src, "theory.sim"), src));
    engine::run(
        &model,
        &RunOptions {
            reps: None,
            seed,
            threads: None,
        },
    )
    .unwrap_or_else(|e| panic!("run failed: {} (line {:?})\n{}", e.message, e.line, src))
}

fn est_vec(v: &[f64]) -> Est {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let se = (var / n).sqrt();
    Est {
        mean,
        hw: t975(v.len() as u32 - 1) * se,
        se,
    }
}

fn est(r: &Report, name: &str) -> Est {
    let m: &Metric = r.metric(name).unwrap_or_else(|| panic!("no metric {name}"));
    let hw = m.half_width.unwrap_or(f64::NAN);
    Est {
        mean: m.mean,
        hw,
        se: hw / t975(m.n - 1),
    }
}

/// Per-replication ratio a/b (for fractions such as balked / arrived).
fn ratio(r: &Report, a: &str, b: &str) -> Est {
    let ma = r.metric(a).unwrap_or_else(|| panic!("no metric {a}"));
    let mb = r.metric(b).unwrap_or_else(|| panic!("no metric {b}"));
    let v: Vec<f64> = ma
        .per_rep
        .iter()
        .zip(&mb.per_rep)
        .map(|(x, y)| x / y)
        .collect();
    est_vec(&v)
}

fn row(case: &str, metric: &str, theory: f64, e: Est, tol: Tol) -> Row {
    let d = e.mean - theory;
    let (pass, rule) = match tol {
        Tol::Rel => (d.abs() <= 2.0 * e.hw && e.hw <= 0.02 * theory.abs(), "rel"),
        Tol::Abs => (d.abs() <= 2.0 * e.hw && e.hw <= 0.005, "abs"),
        Tol::Exact => (d.abs() <= 1e-9, "exact"),
    };
    let dev_se = if e.se > 0.0 {
        d / e.se
    } else if d.abs() <= 1e-9 {
        0.0
    } else {
        f64::INFINITY
    };
    Row {
        case: case.into(),
        metric: metric.into(),
        theory,
        sim: e.mean,
        hw: e.hw,
        dev_se,
        pass,
        rule,
    }
}

fn rel(rows: &mut Vec<Row>, case: &str, r: &Report, metric: &str, theory: f64) {
    rows.push(row(case, metric, theory, est(r, metric), Tol::Rel));
}
fn abs(rows: &mut Vec<Row>, case: &str, r: &Report, metric: &str, theory: f64) {
    rows.push(row(case, metric, theory, est(r, metric), Tol::Abs));
}

pub fn failures(rows: &[Row]) -> String {
    rows.iter()
        .filter(|r| !r.pass)
        .map(|r| {
            format!(
                "{} / {}: theory {} sim {} hw {} ({:.2} se, rule {})",
                r.case, r.metric, r.theory, r.sim, r.hw, r.dev_se, r.rule
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Birth-death steady state on 0..=n_max. `birth(n)`: rate n -> n+1; `death(n)`: rate n -> n-1.
pub fn birth_death(
    n_max: usize,
    birth: impl Fn(usize) -> f64,
    death: impl Fn(usize) -> f64,
) -> Vec<f64> {
    let mut p = vec![1.0; n_max + 1];
    for n in 1..=n_max {
        p[n] = p[n - 1] * birth(n - 1) / death(n);
    }
    let s: f64 = p.iter().sum();
    p.iter().map(|x| x / s).collect()
}

fn run_line(len: f64, reps: u32, seed: u64) -> String {
    format!("run {len} warmup {} reps {reps} seed {seed}", len * 0.1)
}

// ---------------------------------------------------------------- 1. M/M/1
pub fn mm1(rho: f64) -> Vec<Row> {
    let case = format!("M/M/1 rho={rho}");
    let (len, reps) = match rho {
        r if r < 0.6 => (100_000.0, 100),
        r if r < 0.9 => (400_000.0, 100),
        _ => (2_000_000.0, 100),
    };
    let src = format!(
        "resource server 1\narrive customer every exp({}) {{ use server for exp(1) }}\n{}\n",
        1.0 / rho,
        run_line(len, reps, 11)
    );
    let r = compile_run(&src, None);
    let mut rows = vec![];
    abs(&mut rows, &case, &r, "server.utilization", rho);
    // Pollaczek-Khinchine / standard M/M/1 results with mu = 1.
    rel(&mut rows, &case, &r, "server.wait.mean", rho / (1.0 - rho));
    rel(
        &mut rows,
        &case,
        &r,
        "customer.time_in_system.mean",
        1.0 / (1.0 - rho),
    );
    rel(
        &mut rows,
        &case,
        &r,
        "server.queue_length.avg",
        rho * rho / (1.0 - rho),
    );
    rel(&mut rows, &case, &r, "customer.wip", rho / (1.0 - rho));
    rows
}

// ------------------------------------------------- 2. M/M/1 distributions
pub fn mm1_dist() -> Vec<Row> {
    let case = "M/M/1 distributions rho=0.8";
    let rho: f64 = 0.8;
    let src = format!(
        "resource server 1\narrive customer every exp({}) {{ use server for exp(1) }}\n{}\n",
        1.0 / rho,
        run_line(1_000_000.0, 100, 21)
    );
    let r = compile_run(&src, None);
    let mut rows = vec![];
    let rate = 1.0 - rho;
    for (q, name) in [(0.5_f64, "p50"), (0.9, "p90"), (0.99, "p99")] {
        // Sojourn time of M/M/1 is exponential(mu - lambda).
        rel(
            &mut rows,
            case,
            &r,
            &format!("customer.time_in_system.{name}"),
            -(1.0 - q).ln() / rate,
        );
        // P(Wq <= t) = 1 - rho exp(-(mu-lambda) t); quantile is 0 when q <= 1 - rho.
        let t: f64 = if q <= 1.0 - rho {
            0.0
        } else {
            -((1.0 - q) / rho).ln() / rate
        };
        rel(&mut rows, case, &r, &format!("server.wait.{name}"), t);
    }
    rows
}

// ------------------------------------------------------------ 3. M/M/c
/// Erlang C: probability an arrival waits, offered load a = lambda/mu.
fn erlang_c(c: usize, a: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..c {
        term *= a / k as f64;
        sum += term;
    }
    let tc = term * a / c as f64; // a^c / c!
    let top = tc / (1.0 - a / c as f64);
    top / (sum + top)
}

pub fn mmc(c: usize) -> Vec<Row> {
    let case = format!("M/M/{c}");
    let rho = 0.8;
    let lam = rho * c as f64;
    let src = format!(
        "resource server {c}\narrive customer every exp({}) {{ use server for exp(1) }}\n{}\n",
        1.0 / lam,
        run_line(500_000.0 / c as f64 * 2.0, 100, 31 + c as u64)
    );
    let r = compile_run(&src, None);
    let wq = erlang_c(c, lam) / (c as f64 - lam);
    let mut rows = vec![];
    abs(&mut rows, &case, &r, "server.utilization", rho);
    rel(&mut rows, &case, &r, "server.wait.mean", wq);
    rel(&mut rows, &case, &r, "server.queue_length.avg", lam * wq);
    rows
}

// ------------------------------------------------------------ 4. M/G/1
pub struct Dist {
    pub label: &'static str,
    pub src: String,
    pub mean: f64,
    pub m2: f64,
}

fn dist(label: &'static str, src: &str, mean: f64, var: f64) -> Dist {
    Dist {
        label,
        src: src.into(),
        mean,
        m2: var + mean * mean,
    }
}

pub fn mg1_dists() -> Vec<Dist> {
    use libm::tgamma;
    let (a, m, b) = (0.5, 0.8, 1.7);
    let tri_mean = (a + m + b) / 3.0;
    let tri_var = (a * a + m * m + b * b - a * m - a * b - m * b) / 18.0;
    let wb = |k: f64| {
        (
            tgamma(1.0 + 1.0 / k),
            tgamma(1.0 + 2.0 / k) - tgamma(1.0 + 1.0 / k).powi(2),
        )
    };
    let (w15m, w15v) = wb(1.5);
    let (w07m, w07v) = wb(0.7);
    vec![
        dist("constant", "1", 1.0, 0.0),
        dist("erlang(1,4)", "erlang(1, 4)", 1.0, 1.0 / 4.0),
        dist("uniform(0.5,1.5)", "uniform(0.5, 1.5)", 1.0, 1.0 / 12.0),
        dist("tri(0.5,0.8,1.7)", "tri(0.5, 0.8, 1.7)", tri_mean, tri_var),
        dist("lognormal(1,1)", "lognormal(1, 1)", 1.0, 1.0),
        dist("gamma(0.5,2)", "gamma(0.5, 2)", 1.0, 0.5 * 4.0),
        dist(
            "gamma(3,1/3)",
            "gamma(3, 0.3333333333333333)",
            1.0,
            3.0 / 9.0,
        ),
        dist("weibull(1.5,1)", "weibull(1.5, 1)", w15m, w15v),
        dist("weibull(0.7,1)", "weibull(0.7, 1)", w07m, w07v),
    ]
}

pub fn mg1(d: &Dist) -> Vec<Row> {
    let case = format!("M/G/1 {}", d.label);
    let rho = 0.7;
    let lam = rho / d.mean;
    let src = format!(
        "resource server 1\narrive customer every exp({}) {{ use server for {} }}\n{}\n",
        1.0 / lam,
        d.src,
        run_line(500_000.0, 100, 41)
    );
    let r = compile_run(&src, None);
    // Pollaczek-Khinchine: Wq = lambda E[S^2] / (2 (1 - rho)).
    let wq = lam * d.m2 / (2.0 * (1.0 - rho));
    let mut rows = vec![];
    abs(&mut rows, &case, &r, "server.utilization", rho);
    rel(&mut rows, &case, &r, "server.wait.mean", wq);
    rel(
        &mut rows,
        &case,
        &r,
        "customer.time_in_system.mean",
        wq + d.mean,
    );
    rows
}

// ------------------------------------------------------------ 5. M/M/1/K
pub fn mm1k() -> Vec<Row> {
    let case = "M/M/1/K K=5";
    let (lam, k) = (0.9, 5usize);
    let src = format!(
        "resource server 1\narrive customer every exp({}) {{\n  if queue(server) >= {} {{ leave balked }}\n  use server for exp(1)\n}}\n{}\n",
        1.0 / lam,
        k - 1,
        run_line(300_000.0, 100, 51)
    );
    let r = compile_run(&src, None);
    let p = birth_death(k, |_| lam, |_| 1.0);
    let lq: f64 = (1..=k).map(|n| (n - 1) as f64 * p[n]).sum();
    let mut rows = vec![];
    rows.push(row(
        case,
        "balked fraction",
        p[k],
        ratio(&r, "customer.left.balked", "customer.arrived"),
        Tol::Abs,
    ));
    abs(&mut rows, case, &r, "server.utilization", 1.0 - p[0]);
    rel(&mut rows, case, &r, "server.queue_length.avg", lq);
    // Little's law on the served stream: Wq = Lq / (lambda (1 - p_K)).
    rel(
        &mut rows,
        case,
        &r,
        "server.wait.mean",
        lq / (lam * (1.0 - p[k])),
    );
    rows
}

// ------------------------------------------------------------ 6. Erlang B
pub fn erlang_b() -> Vec<Row> {
    let case = "M/M/3/3 Erlang B";
    let (lam, c) = (2.5, 3usize);
    let src = format!(
        "resource server {c}\narrive customer every exp({}) {{\n  if idle(server) == 0 {{ leave blocked }}\n  use server for exp(1)\n}}\n{}\n",
        1.0 / lam,
        run_line(300_000.0, 100, 61)
    );
    let r = compile_run(&src, None);
    let p = birth_death(c, |_| lam, |n| n as f64);
    let mut rows = vec![];
    rows.push(row(
        case,
        "blocking fraction",
        p[c],
        ratio(&r, "customer.left.blocked", "customer.arrived"),
        Tol::Abs,
    ));
    abs(
        &mut rows,
        case,
        &r,
        "server.utilization",
        lam * (1.0 - p[c]) / c as f64,
    );
    rows
}

// ------------------------------------------------------------ 7. reneging
pub fn reneging() -> Vec<Row> {
    let case = "M/M/1+M reneging";
    let (lam, theta) = (1.2, 5.0);
    let src = format!(
        "resource server 1\narrive customer every exp({}) {{\n  use server maxwait exp({theta}) {{ leave reneged }} for exp(1)\n}}\n{}\n",
        1.0 / lam,
        run_line(300_000.0, 100, 71)
    );
    let r = compile_run(&src, None);
    let n_max = 400;
    let p = birth_death(n_max, |_| lam, |n| 1.0 + (n - 1) as f64 / theta);
    let lq: f64 = (1..=n_max).map(|n| (n - 1) as f64 * p[n]).sum();
    let renege_rate: f64 = (1..=n_max).map(|n| (n - 1) as f64 / theta * p[n]).sum();
    let mut rows = vec![];
    rows.push(row(
        case,
        "reneged fraction",
        renege_rate / lam,
        ratio(&r, "server.reneged", "customer.arrived"),
        Tol::Abs,
    ));
    rel(&mut rows, case, &r, "server.queue_length.avg", lq);
    abs(&mut rows, case, &r, "server.utilization", 1.0 - p[0]);
    rows
}

// ------------------------------------------------------------ 8. priority
pub fn priority() -> Vec<Row> {
    let case = "M/M/1 priority (Cobham)";
    let (l1, l2) = (0.3, 0.5);
    let class = |n: &str, lam: f64, pr: u32| {
        format!(
            "arrive {n} every exp({}) {{\n  set t0 = now\n  seize server priority {pr}\n  record wait_{n} = now - t0\n  delay exp(1)\n  release server\n}}\n",
            1.0 / lam
        )
    };
    let src = format!(
        "resource server 1\n{}{}{}\n",
        class("hi", l1, 0),
        class("lo", l2, 1),
        run_line(1_000_000.0, 100, 81)
    );
    let r = compile_run(&src, None);
    // Cobham: Wq_k = R / ((1 - s_{k-1})(1 - s_k)), R = sum lambda_i E[S^2] / 2, exp(1) service: E[S^2] = 2.
    let res = (l1 + l2) * 2.0 / 2.0;
    let (s1, s2) = (l1, l1 + l2);
    let w1 = res / (1.0 - s1);
    let w2 = res / ((1.0 - s1) * (1.0 - s2));
    let mut rows = vec![];
    rel(&mut rows, case, &r, "wait_hi.mean", w1);
    rel(&mut rows, case, &r, "wait_lo.mean", w2);
    // Conservation: the mixed wait is the arrival-weighted average.
    rel(
        &mut rows,
        case,
        &r,
        "server.wait.mean",
        (l1 * w1 + l2 * w2) / (l1 + l2),
    );
    rows
}

// ------------------------------------------------------------ 9. Jackson
pub fn jackson() -> Vec<Row> {
    let case = "Jackson tandem + feedback";
    let (lam, s1, s2, fb) = (0.5, 0.8, 1.0, 0.3);
    let src = format!(
        "resource st1 1\nresource st2 1\narrive customer every exp({}) {{ goto stage1 }}\nprocess stage1 {{\n  use st1 for exp({s1})\n  use st2 for exp({s2})\n  branch {{ {}% {{ goto stage1 }} }}\n}}\n{}\n",
        1.0 / lam,
        fb * 100.0,
        run_line(400_000.0, 100, 91)
    );
    let r = compile_run(&src, None);
    // Traffic equations: both stations see lambda / (1 - fb).
    let l = lam / (1.0 - fb);
    let (r1, r2) = (l * s1, l * s2);
    let lq = |rho: f64| rho * rho / (1.0 - rho);
    let ln = |rho: f64| rho / (1.0 - rho);
    let mut rows = vec![];
    abs(&mut rows, case, &r, "st1.utilization", r1);
    abs(&mut rows, case, &r, "st2.utilization", r2);
    rel(&mut rows, case, &r, "st1.queue_length.avg", lq(r1));
    rel(&mut rows, case, &r, "st2.queue_length.avg", lq(r2));
    // Little's law on the whole network: T = (L1 + L2) / lambda.
    rel(
        &mut rows,
        case,
        &r,
        "customer.time_in_system.mean",
        (ln(r1) + ln(r2)) / lam,
    );
    rows
}

// ------------------------------------------------------------ 10. M/M/inf
pub fn mminf() -> Vec<Row> {
    let case = "M/M/inf";
    let (a, cap) = (5.0, 1000.0);
    let src = format!(
        "resource server {cap}\narrive customer every exp({}) {{\n  record busy_seen = busy(server)\n  use server for exp(1)\n}}\n{}\n",
        1.0 / a,
        run_line(150_000.0, 100, 101)
    );
    let r = compile_run(&src, None);
    let mut rows = vec![];
    rel(&mut rows, case, &r, "customer.wip", a);
    rel(&mut rows, case, &r, "customer.time_in_system.mean", 1.0);
    abs(&mut rows, case, &r, "server.utilization", a / cap);
    // PASTA: an arrival sees Poisson(a) busy units: mean a, standard deviation sqrt(a).
    rel(&mut rows, case, &r, "busy_seen.mean", a);
    rel(&mut rows, case, &r, "busy_seen.sd", a.sqrt());
    rows
}

// ------------------------------------------------------------ 11. NHPP
pub fn nhpp() -> Vec<Row> {
    let case = "Non-homogeneous Poisson";
    let src =
        "arrive x rate { 0: 2, 10: 5, 20: 1 } repeat 30 { leave }\nrun 100 reps 40000 seed 111\n";
    let r = compile_run(src, None);
    // Integral of the rate: 20 + 50 + 10 = 80 per 30-unit cycle; 3 cycles + 10 units at rate 2.
    let theory = 3.0 * 80.0 + 10.0 * 2.0;
    let m = r.metric("x.arrived").unwrap();
    let e = est_vec(&m.per_rep);
    let n = m.per_rep.len() as f64;
    let var = m.per_rep.iter().map(|x| (x - e.mean).powi(2)).sum::<f64>() / (n - 1.0);
    // Poisson: Var(s^2) ~ (lambda + 2 lambda^2) / n.
    let se = ((theory + 2.0 * theory * theory) / n).sqrt();
    let ev = Est {
        mean: var,
        hw: t975(m.per_rep.len() as u32 - 1) * se,
        se,
    };
    vec![
        row(case, "arrivals per replication (mean)", theory, e, Tol::Rel),
        row(
            case,
            "arrivals per replication (variance)",
            theory,
            ev,
            Tol::Rel,
        ),
    ]
}

// ------------------------------------------------------------ 12. lifo vs fifo
pub fn lifo() -> Vec<Row> {
    let case = "LIFO vs FIFO M/M/1 rho=0.8";
    let rho: f64 = 0.8;
    let mk = |tag: &str, seed: u64| {
        let src = format!(
            "resource server 1 {tag}\narrive customer every exp({}) {{ use server for exp(1) }}\n{}\n",
            1.0 / rho,
            run_line(1_000_000.0, 100, seed)
        );
        compile_run(&src, None)
    };
    let (f, l) = (mk("", 121), mk("lifo", 122));
    let wq = rho / (1.0 - rho);
    // FIFO: P(Wq=0) = 1-rho, else exponential(mu-lambda): E[Wq^2] = 2 rho/(mu-lambda)^2.
    let fifo_sd = (2.0 * rho / (1.0 - rho).powi(2) - wq * wq).sqrt();
    let mut rows = vec![];
    rel(&mut rows, case, &f, "server.wait.mean", wq);
    rel(&mut rows, case, &l, "server.wait.mean", wq);
    rows.last_mut().unwrap().metric = "server.wait.mean (lifo)".into();
    rows[0].metric = "server.wait.mean (fifo)".into();
    rel(&mut rows, case, &f, "server.wait.sd", fifo_sd);
    rows.last_mut().unwrap().metric = "server.wait.sd (fifo)".into();
    let sd_f = &f.metric("server.wait.sd").unwrap().per_rep;
    let sd_l = &l.metric("server.wait.sd").unwrap().per_rep;
    let diff: Vec<f64> = sd_l.iter().zip(sd_f).map(|(a, b)| a - b).collect();
    let e = est_vec(&diff);
    let mut rw = row(case, "sd(lifo) - sd(fifo) > 0", 0.0, e, Tol::Abs);
    rw.pass = e.mean - e.hw > 0.0;
    rw.rule = "gt0";
    rows.push(rw);
    rows
}

// ------------------------------------------------------------ 13. schedule
pub fn schedule() -> Vec<Row> {
    let case = "Capacity schedule (exact)";
    let src = "resource server schedule { 0: 1, 4.5: 3 }\n\
               arrive job every 1 first 0 limit 6 { use server for 3 }\n\
               run 20 reps 3 seed 131\n";
    let r = compile_run(src, None);
    // Starts: 0, 3, 4.5, 4.5, 6, 7.5 for arrivals at 0..5, so waits 0, 2, 2.5, 1.5, 2, 2.5.
    // Capacity is 1 up to 4.5 and 3 afterwards; busy-integral 6 * 3 = 18, capacity-integral 4.5 + 15.5 * 3 = 51.
    // Queue: [2,3] at t=3, [2,3,4] at t=4, then the capacity jump at 4.5 starts jobs 2 and 3, so the peak is 3.
    let mut rows = vec![];
    for (name, t) in [
        ("job.arrived", 6.0),
        ("server.served", 6.0),
        ("server.wait.count", 6.0),
        ("server.wait.mean", 1.75),
        ("server.wait.min", 0.0),
        ("server.wait.max", 2.5),
        ("job.time_in_system.mean", 4.75),
        ("job.time_in_system.max", 5.5),
        ("server.utilization", 18.0 / 51.0),
        ("server.queue_length.max", 3.0),
    ] {
        rows.push(row(case, name, t, est(&r, name), Tol::Exact));
    }
    rows
}

// ------------------------------------------------------------ 14. until done
pub fn until_done() -> Vec<Row> {
    let case = "Run until done (500 jobs)";
    let src = "resource server 1\n\
               arrive order every 0 first 0 limit 500 { use server for uniform(2, 4) }\n\
               run until done reps 40000 seed 141\n";
    let r = compile_run(src, None);
    let m = r.metric("finish_time").unwrap();
    let e = est_vec(&m.per_rep);
    let n = m.per_rep.len() as f64;
    let var = m.per_rep.iter().map(|x| (x - e.mean).powi(2)).sum::<f64>() / (n - 1.0);
    let theory_var = 500.0 * 4.0 / 12.0;
    // Sum of 500 uniforms is near-normal: se(s^2) = sigma^2 sqrt(2 / (n-1)).
    let se = theory_var * (2.0 / (n - 1.0)).sqrt();
    let ev = Est {
        mean: var,
        hw: t975(m.per_rep.len() as u32 - 1) * se,
        se,
    };
    vec![
        row(case, "finish_time mean", 1500.0, e, Tol::Rel),
        row(case, "finish_time variance", theory_var, ev, Tol::Rel),
    ]
}

// ------------------------------------------------------------ 15. coverage
pub fn coverage() -> Vec<Row> {
    let case = "95% CI calibration (400 experiments)";
    let src = "resource server 1\n\
               arrive customer every exp(2) { use server for exp(1) }\n\
               run 1000 warmup 200 reps 10\n";
    let (model, _) = lang::compile(src, &[]).unwrap();
    let truth = 2.0; // W = 1 / (mu - lambda)
    let n_exp = 400u64;
    let mut hit = 0;
    for seed in 1..=n_exp {
        let r = engine::run(
            &model,
            &RunOptions {
                reps: None,
                seed: Some(seed),
                threads: None,
            },
        )
        .unwrap();
        let m = r.metric("customer.time_in_system.mean").unwrap();
        if (m.mean - truth).abs() <= m.half_width.unwrap() {
            hit += 1;
        }
    }
    let cov = hit as f64 / n_exp as f64;
    let se = (0.95 * 0.05 / n_exp as f64).sqrt();
    let mut rw = row(
        case,
        "coverage of mean time_in_system",
        0.95,
        Est {
            mean: cov,
            hw: 1.96 * se,
            se,
        },
        Tol::Abs,
    );
    rw.pass = (0.91..=0.98).contains(&cov);
    rw.rule = "91-98%";
    vec![rw]
}

pub fn all_cases() -> Vec<Box<dyn Fn() -> Vec<Row>>> {
    let mut v: Vec<Box<dyn Fn() -> Vec<Row>>> = vec![];
    for rho in [0.5, 0.8, 0.95] {
        v.push(Box::new(move || mm1(rho)));
    }
    v.push(Box::new(mm1_dist));
    for c in [2, 5] {
        v.push(Box::new(move || mmc(c)));
    }
    for i in 0..mg1_dists().len() {
        v.push(Box::new(move || mg1(&mg1_dists()[i])));
    }
    v.push(Box::new(mm1k));
    v.push(Box::new(erlang_b));
    v.push(Box::new(reneging));
    v.push(Box::new(priority));
    v.push(Box::new(jackson));
    v.push(Box::new(mminf));
    v.push(Box::new(nhpp));
    v.push(Box::new(lifo));
    v.push(Box::new(schedule));
    v.push(Box::new(until_done));
    v.push(Box::new(coverage));
    v
}
