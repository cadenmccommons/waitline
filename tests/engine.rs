use waitline::engine::*;
use waitline::ir::*;

// ------------------------------------------------------------------ builder

struct B {
    m: Model,
    line: u32,
}

fn n(x: f64) -> Expr {
    Expr::Num(x)
}
fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}

impl B {
    fn new(length: f64, warmup: f64, reps: u32, seed: u64) -> B {
        B {
            m: Model {
                unit: TimeUnit::Minutes,
                params: vec![],
                resources: vec![],
                sources: vec![],
                processes: vec![],
                code: vec![],
                exits: vec!["done".to_string()],
                attrs: vec![],
                records: vec![],
                sites: vec![],
                run: RunSpec::For {
                    length,
                    warmup,
                    reps,
                    seed,
                },
            },
            line: 0,
        }
    }
    fn until_done(reps: u32) -> B {
        let mut b = B::new(1.0, 0.0, reps, 1);
        b.m.run = RunSpec::UntilDone { reps, seed: 1 };
        b
    }
    fn res(&mut self, name: &str, cap: u32) -> u16 {
        self.res_cap(name, Capacity::Fixed(cap), false)
    }
    fn res_cap(&mut self, name: &str, capacity: Capacity, lifo: bool) -> u16 {
        self.m.resources.push(Resource {
            name: name.to_string(),
            capacity,
            lifo,
            line: 1,
        });
        (self.m.resources.len() - 1) as u16
    }
    fn exit(&mut self, name: &str) -> u16 {
        self.m.exits.push(name.to_string());
        (self.m.exits.len() - 1) as u16
    }
    fn site(&mut self) -> u32 {
        self.m.sites.push(1);
        (self.m.sites.len() - 1) as u32
    }
    fn emit(&mut self, op: Op) -> Pc {
        self.line += 1;
        self.m.code.push(Instr {
            op,
            line: self.line,
        });
        (self.m.code.len() - 1) as Pc
    }
    fn pc_line(&self, pc: Pc) -> u32 {
        self.m.code[pc as usize].line
    }
    fn expd(&mut self, mean: f64) -> Expr {
        let site = self.site();
        Expr::Draw {
            site,
            dist: Dist::Exp {
                mean: Box::new(n(mean)),
            },
        }
    }
    fn seize(&mut self, res: u16, qty: u32, prio: f64) -> Pc {
        self.emit(Op::Seize {
            res,
            qty,
            priority: n(prio),
            maxwait: None,
        })
    }
    /// seize, delay, release, leave
    fn use_for(&mut self, res: u16, qty: u32, prio: f64, d: Expr) -> Pc {
        let e = self.seize(res, qty, prio);
        self.emit(Op::Delay(d));
        self.emit(Op::Release { res, qty });
        self.emit(Op::Leave { exit: 0 });
        e
    }
    fn src(
        &mut self,
        name: &str,
        arrivals: Arrivals,
        entry: Pc,
        limit: Option<u64>,
        until: Option<f64>,
    ) {
        self.m.sources.push(Source {
            name: name.to_string(),
            arrivals,
            limit,
            until,
            entry,
            line: 100 + self.m.sources.len() as u32,
        });
    }
    /// One entity at time `t`.
    fn once(&mut self, name: &str, t: f64, entry: Pc) {
        self.src(
            name,
            Arrivals::Every {
                gap: n(1.0),
                first: Some(n(t)),
            },
            entry,
            Some(1),
            None,
        );
    }
    fn every(&mut self, name: &str, gap: f64, first: Option<f64>, entry: Pc, limit: Option<u64>) {
        self.src(
            name,
            Arrivals::Every {
                gap: n(gap),
                first: first.map(n),
            },
            entry,
            limit,
            None,
        );
    }
    fn run(&self) -> Report {
        run(&self.m, &RunOptions::default()).unwrap()
    }
}

fn val(r: &Report, name: &str) -> f64 {
    r.metric(name)
        .unwrap_or_else(|| panic!("no metric {name}"))
        .mean
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * (1.0 + b.abs()), "{a} vs {b}");
}

// -------------------------------------------------------------- determinism

#[test]
fn constant_gap_two_service_one() {
    let mut b = B::new(100.0, 0.0, 1, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(1.0));
    b.every("c", 2.0, Some(0.0), e, None);
    let rep = b.run();
    assert_eq!(val(&rep, "R.utilization"), 0.5);
    assert_eq!(val(&rep, "R.wait.mean"), 0.0);
    assert_eq!(val(&rep, "R.wait.max"), 0.0);
    assert_eq!(val(&rep, "R.served"), 50.0);
    assert_eq!(val(&rep, "c.arrived"), 50.0);
    assert_eq!(val(&rep, "c.left"), 50.0);
    assert_eq!(val(&rep, "c.in_system_at_end"), 0.0);
    assert_eq!(val(&rep, "c.time_in_system.mean"), 1.0);
    assert_eq!(val(&rep, "R.queue_length.max"), 0.0);
    assert_eq!(rep.length, Some(100.0));
    assert_eq!(rep.unit, "min");
    assert!(rep.metric("c.left.done").is_none());
    assert!(rep.events > 0);
}

#[test]
fn overloaded_by_hand() {
    // gap 1, service 1.5, capacity 1, run 30; customer k arrives at k (k = 1..29)
    let mut b = B::new(30.0, 0.0, 1, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(1.5));
    b.every("c", 1.0, None, e, None);
    let rep = b.run();
    assert_eq!(val(&rep, "c.arrived"), 29.0);
    assert_eq!(val(&rep, "R.wait.count"), 20.0);
    close(val(&rep, "R.wait.mean"), 4.75);
    close(val(&rep, "R.wait.max"), 9.5);
    close(val(&rep, "R.wait.min"), 0.0);
    close(val(&rep, "R.wait.p50"), 4.75);
    close(val(&rep, "R.served"), 20.0);
    assert_eq!(val(&rep, "c.left"), 19.0);
    assert_eq!(val(&rep, "c.in_system_at_end"), 10.0);
    close(val(&rep, "R.utilization"), 29.0 / 30.0);
    close(val(&rep, "R.queue_length.avg"), 140.0 / 30.0);
    close(val(&rep, "R.queue_length.max"), 10.0);
    close(val(&rep, "c.time_in_system.mean"), 6.0);
    close(val(&rep, "c.time_in_system.min"), 1.5);
    close(val(&rep, "c.time_in_system.max"), 10.5);
    close(val(&rep, "c.wip"), 169.0 / 30.0);
}

#[test]
fn priority_order() {
    let mut b = B::new(50.0, 0.0, 1, 1);
    let r = b.res("R", 1);
    let hold = b.use_for(r, 1, 0.0, n(10.0));
    let lo = b.use_for(r, 1, 5.0, n(1.0));
    let hi = b.use_for(r, 1, -1.0, n(1.0));
    let mid = b.use_for(r, 1, 0.0, n(1.0));
    b.once("hold", 0.0, hold);
    b.once("lo", 1.0, lo);
    b.once("hi", 2.0, hi);
    b.once("mid", 3.0, mid);
    let rep = b.run();
    // hold ends 10; hi 10-11; mid 11-12; lo 12-13
    close(val(&rep, "hi.time_in_system.mean"), 9.0);
    close(val(&rep, "mid.time_in_system.mean"), 9.0);
    close(val(&rep, "lo.time_in_system.mean"), 12.0);
}

fn order_model(lifo: bool) -> Report {
    let mut b = B::new(50.0, 0.0, 1, 1);
    let r = b.res_cap("R", Capacity::Fixed(1), lifo);
    let hold = b.use_for(r, 1, 0.0, n(10.0));
    let e = b.use_for(r, 1, 0.0, n(1.0));
    b.once("hold", 0.0, hold);
    b.once("a", 1.0, e);
    b.once("b", 2.0, e);
    b.once("c", 3.0, e);
    b.run()
}

#[test]
fn fifo_and_lifo() {
    let f = order_model(false);
    close(val(&f, "a.time_in_system.mean"), 10.0);
    close(val(&f, "b.time_in_system.mean"), 10.0);
    close(val(&f, "c.time_in_system.mean"), 10.0);
    let l = order_model(true);
    close(val(&l, "c.time_in_system.mean"), 8.0);
    close(val(&l, "b.time_in_system.mean"), 10.0);
    close(val(&l, "a.time_in_system.mean"), 12.0);
}

#[test]
fn head_of_line_blocking() {
    let mut b = B::new(50.0, 0.0, 1, 1);
    let r = b.res("R", 2);
    let hold = b.use_for(r, 1, 0.0, n(10.0));
    let big = b.use_for(r, 2, 0.0, n(1.0));
    let small = b.use_for(r, 1, 0.0, n(1.0));
    b.once("hold", 0.0, hold);
    b.once("big", 1.0, big);
    b.once("small", 2.0, small);
    let rep = b.run();
    close(val(&rep, "big.time_in_system.mean"), 10.0);
    // small could fit at t=2 but may not pass big: starts 11, ends 12
    close(val(&rep, "small.time_in_system.mean"), 10.0);
}

#[test]
fn capacity_schedule() {
    let mut b = B::new(20.0, 0.0, 1, 1);
    let sched = Table {
        points: vec![(0.0, 2.0), (5.0, 1.0), (8.0, 3.0)],
        period: None,
    };
    let r = b.res_cap("R", Capacity::Schedule(sched), false);
    let h = b.use_for(r, 1, 0.0, n(6.0));
    let w = b.use_for(r, 1, 0.0, n(4.0));
    let w2 = b.use_for(r, 1, 0.0, n(1.0));
    b.every("h", 0.0, Some(0.0), h, Some(2));
    b.once("w", 1.0, w);
    b.once("w2", 2.0, w2);
    let rep = b.run();
    // grants: h at 0, 0; w at 6 (wait 5, the drop to 1 blocks it until busy < 1); w2 at 8 (wait 6)
    assert_eq!(val(&rep, "R.wait.count"), 4.0);
    close(val(&rep, "R.wait.mean"), 2.75);
    close(val(&rep, "R.wait.max"), 6.0);
    close(val(&rep, "w.time_in_system.mean"), 9.0);
    close(val(&rep, "w2.time_in_system.mean"), 7.0);
    // capacity integral 2*5 + 1*3 + 3*12 = 49; busy counts min(busy, capacity): the second
    // holder finishing after the drop to 1 is not counted, so 10 + 1 + 2 + 2 + 1 = 16
    close(val(&rep, "R.utilization"), 16.0 / 49.0);
}

#[test]
fn periodic_capacity() {
    // capacity 1 for [0,3), 0 for [3,4) repeating every 4; one job of 1 arriving at 3.5 starts at 4
    let mut b = B::new(20.0, 0.0, 1, 1);
    let sched = Table {
        points: vec![(0.0, 1.0), (3.0, 0.0)],
        period: Some(4.0),
    };
    let r = b.res_cap("R", Capacity::Schedule(sched), false);
    let e = b.use_for(r, 1, 0.0, n(1.0));
    b.once("j", 3.5, e);
    let rep = b.run();
    close(val(&rep, "R.wait.mean"), 0.5);
    // capacity integral: 5 cycles of 3 = 15
    close(val(&rep, "R.utilization"), 1.0 / 15.0);
}

fn maxwait_model(wait: f64, hold_at: f64) -> (B, Pc) {
    let mut b = B::new(200.0, 0.0, 1, 1);
    let r = b.res("R", 1);
    let hold = b.use_for(r, 1, 0.0, n(10.0));
    let reneged = b.exit("reneged");
    let imp = b.emit(Op::Seize {
        res: r,
        qty: 1,
        priority: n(0.0),
        maxwait: Some(MaxWait {
            wait: n(wait),
            on_timeout: 0, // patched below
        }),
    });
    b.emit(Op::Delay(n(1.0)));
    b.emit(Op::Release { res: r, qty: 1 });
    b.emit(Op::Leave { exit: 0 });
    let t = b.emit(Op::Leave { exit: reneged });
    if let Op::Seize {
        maxwait: Some(m), ..
    } = &mut b.m.code[imp as usize].op
    {
        m.on_timeout = t;
    }
    b.once("hold", 0.0, hold);
    b.once("imp", hold_at, imp);
    (b, imp)
}

#[test]
fn maxwait_reneging() {
    let (mut b, _) = maxwait_model(3.0, 1.0);
    let pat = {
        let r = 0;
        b.use_for(r, 1, 0.0, n(1.0))
    };
    b.once("pat", 2.0, pat);
    let rep = b.run();
    assert_eq!(val(&rep, "R.reneged"), 1.0);
    assert_eq!(val(&rep, "imp.left.reneged"), 1.0);
    assert_eq!(val(&rep, "imp.left.done"), 0.0);
    close(val(&rep, "imp.time_in_system.mean"), 3.0);
    // hold 0-10, pat 10-11 after waiting 8; the reneger left the queue at 4
    assert_eq!(val(&rep, "R.served"), 2.0);
    close(val(&rep, "pat.time_in_system.mean"), 9.0);
}

#[test]
fn maxwait_cancelled_when_granted() {
    let (b, _) = maxwait_model(100.0, 1.0);
    let rep = b.run();
    assert_eq!(val(&rep, "R.reneged"), 0.0);
    assert_eq!(val(&rep, "imp.left.done"), 1.0);
    close(val(&rep, "imp.time_in_system.mean"), 10.0); // arrive 1, served 10-11
}

#[test]
fn maxwait_zero_and_negative() {
    let (b, imp) = maxwait_model(0.0, 1.0);
    let rep = b.run();
    assert_eq!(val(&rep, "R.reneged"), 1.0);
    close(val(&rep, "imp.time_in_system.mean"), 0.0);
    assert!(rep.warnings.iter().all(|w| w.kind != "clamped"));
    // free resource and maxwait 0: served at once
    let (b2, _) = maxwait_model(0.0, 11.0);
    let rep2 = b2.run();
    assert_eq!(val(&rep2, "R.reneged"), 0.0);
    close(val(&rep2, "imp.time_in_system.mean"), 1.0);
    // negative: clamped warning at the seize line
    let (b3, imp3) = maxwait_model(-2.0, 1.0);
    let rep3 = b3.run();
    assert_eq!(val(&rep3, "R.reneged"), 1.0);
    let w = rep3.warnings.iter().find(|w| w.kind == "clamped").unwrap();
    assert_eq!(w.line, Some(b3.pc_line(imp3)));
    let _ = imp;
}

#[test]
fn branch_fixed_seed() {
    let mut b = B::new(100000.0, 0.0, 2, 7);
    let a = b.exit("a");
    let site = b.site();
    let br = b.emit(Op::Branch {
        site,
        arms: vec![(0.3, 0)],
        otherwise: 0,
    });
    let la = b.emit(Op::Leave { exit: a });
    let ld = b.emit(Op::Leave { exit: 0 });
    if let Op::Branch {
        arms, otherwise, ..
    } = &mut b.m.code[br as usize].op
    {
        arms[0].1 = la;
        *otherwise = ld;
    }
    b.every("x", 1.0, None, br, Some(10000));
    let r1 = b.run();
    let r2 = b.run();
    let names: Vec<&str> = r1.metrics.iter().map(|m| m.name.as_str()).collect();
    let ia = names.iter().position(|s| *s == "x.left.done").unwrap();
    assert_eq!(names[ia + 1], "x.left.a");
    for rep in 0..2 {
        let fa = r1.metric("x.left.a").unwrap().per_rep[rep];
        let fd = r1.metric("x.left.done").unwrap().per_rep[rep];
        assert_eq!(fa + fd, 10000.0);
        assert!(
            (fa - 3000.0).abs() < 4.0 * (10000.0f64 * 0.21).sqrt(),
            "{fa}"
        );
    }
    assert_eq!(
        r1.metric("x.left.a").unwrap().per_rep,
        r2.metric("x.left.a").unwrap().per_rep
    );
}

#[test]
fn limit_until_first_and_end() {
    let mk = |gap: f64, first: Option<f64>, limit: Option<u64>, until: Option<f64>, len: f64| {
        let mut b = B::new(len, 0.0, 1, 1);
        let e = b.emit(Op::Leave { exit: 0 });
        b.src(
            "s",
            Arrivals::Every {
                gap: n(gap),
                first: first.map(n),
            },
            e,
            limit,
            until,
        );
        val(&b.run(), "s.arrived")
    };
    assert_eq!(mk(1.0, None, Some(5), None, 100.0), 5.0);
    assert_eq!(mk(1.0, None, None, Some(10.5), 100.0), 10.0);
    assert_eq!(mk(1.0, None, None, Some(10.0), 100.0), 10.0); // not later than until
    assert_eq!(mk(2.0, Some(3.0), None, None, 10.0), 4.0); // 3 5 7 9
    assert_eq!(mk(5.0, None, None, None, 10.0), 1.0); // 5; 10 is the end
    assert_eq!(mk(1.0, None, Some(0), None, 10.0), 0.0);
}

#[test]
fn run_until_done() {
    let mut b = B::until_done(3);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(2.0));
    b.every("o", 0.0, Some(0.0), e, Some(3));
    let rep = b.run();
    assert_eq!(rep.length, None);
    assert_eq!(rep.metrics.last().unwrap().name, "finish_time");
    assert_eq!(rep.metrics.last().unwrap().per_rep, vec![6.0; 3]);
    assert_eq!(val(&rep, "o.left"), 3.0);
    assert_eq!(val(&rep, "R.utilization"), 1.0);
    close(val(&rep, "R.wait.mean"), 2.0); // 0, 2, 4
    // one rep: no interval
    let one = run(
        &b.m,
        &RunOptions {
            reps: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(one.metric("finish_time").unwrap().half_width, None);
    close(
        one.metric("finish_time").unwrap().half_width.unwrap_or(0.0),
        0.0,
    );
}

#[test]
fn warmup_reset() {
    let mut b = B::new(100.0, 50.0, 1, 1);
    let e = b.emit(Op::Delay(n(7.0)));
    b.emit(Op::Leave { exit: 0 });
    b.every("s", 10.0, Some(5.0), e, None);
    let rep = b.run();
    assert_eq!(rep.warmup, 50.0);
    assert_eq!(val(&rep, "s.arrived"), 5.0); // 55 65 75 85 95
    assert_eq!(val(&rep, "s.left"), 5.0); // 45's exit at 52 counts, 95's at 102 does not
    assert_eq!(val(&rep, "s.in_system_at_end"), 1.0);
    close(val(&rep, "s.time_in_system.mean"), 7.0);
    close(val(&rep, "s.wip"), 35.0 / 50.0);
}

#[test]
fn warmup_resource_state_untouched() {
    let mut b = B::new(100.0, 50.0, 1, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(60.0));
    b.once("long", 0.0, e);
    let rep = b.run();
    // busy until 60 only, though the seize was before warm-up: 10 of the 50 measured
    close(val(&rep, "R.utilization"), 0.2);
    assert_eq!(val(&rep, "R.served"), 0.0);
    assert!(val(&rep, "R.wait.mean").is_nan());
    assert_eq!(rep.metric("R.wait.mean").unwrap().n, 0);
}

#[test]
fn leave_while_holding() {
    let mut b = B::new(10.0, 0.0, 1, 1);
    let r = b.res("R", 1);
    let e = b.seize(r, 1, 0.0);
    let l = b.emit(Op::Leave { exit: 0 });
    b.every("s", 2.0, Some(0.0), e, Some(3));
    let rep = b.run();
    assert_eq!(val(&rep, "R.served"), 3.0);
    assert_eq!(val(&rep, "R.wait.max"), 0.0);
    let w = rep
        .warnings
        .iter()
        .find(|w| w.kind == "held_at_leave")
        .unwrap();
    assert_eq!(w.line, Some(b.pc_line(l)));
    assert!(w.message.contains('3'));
}

#[test]
fn errors() {
    // release more than held
    let mut b = B::new(10.0, 0.0, 4, 1);
    let r = b.res("R", 2);
    let e = b.emit(Op::Release { res: r, qty: 1 });
    b.emit(Op::Leave { exit: 0 });
    b.every("s", 1.0, None, e, None);
    let err = run(&b.m, &RunOptions::default()).unwrap_err();
    assert_eq!(err.line, Some(b.pc_line(e)));
    assert_eq!(err.rep, 0);
    assert_eq!(err.time, 1.0);
    assert!(err.message.contains("release"));

    // zero-delay loops
    let mut b = B::new(10.0, 0.0, 1, 1);
    let e = b.emit(Op::Jump(0));
    b.once("s", 1.0, e);
    let err = run(&b.m, &RunOptions::default()).unwrap_err();
    assert!(err.message.contains("1,000,000"), "{}", err.message);

    let mut b = B::new(10.0, 0.0, 1, 1);
    let e = b.emit(Op::Delay(n(0.0)));
    b.emit(Op::Jump(0));
    b.once("s", 1.0, e);
    let err = run(&b.m, &RunOptions::default()).unwrap_err();
    assert!(err.message.contains("1,000,000"), "{}", err.message);

    // non-finite delay
    let mut b = B::new(10.0, 0.0, 1, 1);
    let e = b.emit(Op::Delay(n(f64::INFINITY)));
    b.once("s", 1.0, e);
    assert!(run(&b.m, &RunOptions::default()).is_err());
}

fn eval_in_model(expr: Expr) -> Result<f64, RunError> {
    let mut b = B::new(50.0, 0.0, 1, 1);
    b.res("R", 3);
    b.m.attrs.push("a".to_string());
    b.m.records.push("r".to_string());
    let e = b.emit(Op::Set {
        attr: 0,
        value: n(5.0),
    });
    b.emit(Op::Seize {
        res: 0,
        qty: 1,
        priority: n(0.0),
        maxwait: None,
    });
    b.emit(Op::Delay(n(4.0)));
    b.emit(Op::Record {
        record: 0,
        value: expr,
    });
    b.emit(Op::Leave { exit: 0 });
    b.every("s", 1.0, Some(0.0), e, Some(1));
    run(&b.m, &RunOptions::default()).map(|r| val(&r, "r.mean"))
}

#[test]
fn expressions() {
    use BinOp::*;
    let neg = |x: f64| Expr::Neg(Box::new(n(x)));
    let call = |f: Func, a: Vec<f64>| Expr::Call(f, a.into_iter().map(n).collect());
    let cases: Vec<(Expr, f64)> = vec![
        (bin(Rem, n(7.0), n(3.0)), 1.0),
        (bin(Rem, neg(7.0), n(3.0)), -1.0),
        (call(Func::Round, vec![2.5]), 3.0),
        (Expr::Call(Func::Round, vec![neg(2.5)]), -3.0),
        (call(Func::Round, vec![2.4]), 2.0),
        (Expr::Call(Func::Floor, vec![neg(1.5)]), -2.0),
        (Expr::Call(Func::Ceil, vec![neg(1.5)]), -1.0),
        (Expr::Call(Func::Abs, vec![neg(3.0)]), 3.0),
        (call(Func::Min, vec![3.0, 1.0, 2.0]), 1.0),
        (call(Func::Max, vec![3.0, 1.0, 2.0]), 3.0),
        (bin(Lt, n(1.0), n(2.0)), 1.0),
        (bin(Le, n(2.0), n(2.0)), 1.0),
        (bin(Gt, n(1.0), n(2.0)), 0.0),
        (bin(Ge, n(1.0), n(2.0)), 0.0),
        (bin(Eq, n(2.0), n(2.0)), 1.0),
        (bin(Ne, n(2.0), n(2.0)), 0.0),
        (bin(And, n(1.0), n(0.0)), 0.0),
        (bin(And, n(3.0), n(2.0)), 1.0),
        (bin(Or, n(0.0), n(2.0)), 1.0),
        (bin(Or, n(0.0), n(0.0)), 0.0),
        (Expr::Not(Box::new(n(0.0))), 1.0),
        (Expr::Not(Box::new(n(5.0))), 0.0),
        (Expr::Attr(0), 5.0),
        (Expr::Now, 4.0),
        (Expr::Age, 4.0),
        (Expr::Busy(0), 1.0),
        (Expr::Idle(0), 2.0),
        (Expr::CapacityOf(0), 3.0),
        (Expr::Queue(0), 0.0),
        (Expr::Wip(0), 1.0),
        (
            bin(
                Sub,
                bin(Mul, bin(Add, n(1.0), n(2.0)), n(3.0)),
                bin(Div, n(4.0), n(2.0)),
            ),
            7.0,
        ),
        (bin(And, n(0.0), bin(Div, n(1.0), n(0.0))), 0.0), // short-circuit
    ];
    for (e, want) in cases {
        let got = eval_in_model(e.clone()).unwrap();
        assert_eq!(got, want, "{e:?}");
    }
    for bad in [
        bin(Div, n(1.0), n(0.0)),
        bin(Rem, n(1.0), n(0.0)),
        n(f64::INFINITY),
        n(f64::NAN),
        Expr::Draw {
            site: 0,
            dist: Dist::Exp {
                mean: Box::new(n(-1.0)),
            },
        },
    ] {
        // site 0 must exist for the draw case
        let mut b = B::new(50.0, 0.0, 1, 1);
        b.site();
        b.m.records.push("r".to_string());
        let e = b.emit(Op::Record {
            record: 0,
            value: bad.clone(),
        });
        b.emit(Op::Leave { exit: 0 });
        b.once("s", 0.0, e);
        let err = run(&b.m, &RunOptions::default()).unwrap_err();
        assert_eq!(err.line, Some(b.pc_line(e)), "{bad:?}");
    }
}

#[test]
fn clamped_delay_warning() {
    let mut b = B::new(10.0, 0.0, 2, 1);
    let e = b.emit(Op::Delay(Expr::Neg(Box::new(n(1.0)))));
    b.emit(Op::Leave { exit: 0 });
    b.every("s", 1.0, None, e, Some(2));
    let rep = b.run();
    let w = rep.warnings.iter().find(|w| w.kind == "clamped").unwrap();
    assert_eq!(w.line, Some(b.pc_line(e)));
    assert!(w.message.contains('4')); // 2 arrivals x 2 reps
    assert_eq!(val(&rep, "s.time_in_system.mean"), 0.0);
}

#[test]
fn warnings_few_reps_and_growing() {
    let mut b = B::new(1000.0, 0.0, 5, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(2.0));
    b.every("c", 1.0, None, e, None);
    let rep = b.run();
    assert!(rep.warnings.iter().any(|w| w.kind == "few_reps"));
    assert!(rep.warnings.iter().any(|w| w.kind == "growing_queue"));
    b.m.run = RunSpec::For {
        length: 1000.0,
        warmup: 0.0,
        reps: 10,
        seed: 1,
    };
    let rep = b.run();
    assert!(!rep.warnings.iter().any(|w| w.kind == "few_reps"));
    // stable model: no growing queue
    let mut b = B::new(1000.0, 0.0, 10, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(0.5));
    b.every("c", 1.0, None, e, None);
    assert!(b.run().warnings.is_empty());
}

#[test]
fn metric_names_and_order() {
    let mut b = B::until_done(2);
    let r = b.res("R", 1);
    b.m.records.push("rec".to_string());
    let lost = b.exit("lost");
    let e = b.emit(Op::Seize {
        res: r,
        qty: 1,
        priority: n(0.0),
        maxwait: None,
    });
    let j = b.emit(Op::JumpIfNot {
        cond: n(1.0),
        target: 0,
    });
    b.emit(Op::Release { res: r, qty: 1 });
    b.emit(Op::Record {
        record: 0,
        value: n(1.0),
    });
    b.emit(Op::Leave { exit: 0 });
    let t = b.emit(Op::Leave { exit: lost });
    if let Op::JumpIfNot { target, .. } = &mut b.m.code[j as usize].op {
        *target = t;
    }
    b.every("s", 1.0, Some(0.0), e, Some(1));
    let rep = b.run();
    let got: Vec<&str> = rep.metrics.iter().map(|m| m.name.as_str()).collect();
    let mut want = vec![
        "s.arrived",
        "s.left",
        "s.left.done",
        "s.left.lost",
        "s.in_system_at_end",
        "s.wip",
    ];
    let obs = ["count", "mean", "sd", "min", "max", "p50", "p90", "p99"];
    want.extend(
        obs.iter()
            .map(|o| &*Box::leak(format!("s.time_in_system.{o}").into_boxed_str())),
    );
    want.extend(["R.utilization", "R.queue_length.avg", "R.queue_length.max"]);
    want.extend(
        obs.iter()
            .map(|o| &*Box::leak(format!("R.wait.{o}").into_boxed_str())),
    );
    want.extend(["R.served", "R.reneged"]);
    want.extend(
        obs.iter()
            .map(|o| &*Box::leak(format!("rec.{o}").into_boxed_str())),
    );
    want.push("finish_time");
    assert_eq!(got, want);
    // the JumpIfNot target is reachable only on the jump; cond 1 never jumps
    assert_eq!(val(&rep, "s.left.lost"), 0.0);
    assert_eq!(val(&rep, "s.left.done"), 1.0);
    assert_eq!(rep.metric("s.time_in_system.sd").unwrap().n, 0);
}

// -------------------------------------------------------------- queueing theory

fn mmc(lambda: f64, mu: f64, c: u32, length: f64, warmup: f64, reps: u32) -> Model {
    let mut b = B::new(length, warmup, reps, 20240601);
    let r = b.res("srv", c);
    let gap = b.expd(1.0 / lambda);
    let svc = b.expd(1.0 / mu);
    let e = b.use_for(r, 1, 0.0, svc);
    b.src("cust", Arrivals::Every { gap, first: None }, e, None, None);
    b.m
}

fn within(rep: &Report, name: &str, theory: f64) {
    let m = rep.metric(name).unwrap();
    let hw = m.half_width.unwrap();
    assert!(
        hw < 0.03 * theory,
        "{name}: half-width {hw} not under 3% of {theory} (mean {})",
        m.mean
    );
    assert!(
        (m.mean - theory).abs() <= 3.0 * hw,
        "{name}: {} +- {hw} vs theory {theory}",
        m.mean
    );
}

#[test]
fn mm1_half_load() {
    let rep = run(
        &mmc(0.5, 1.0, 1, 20_000.0, 2_000.0, 40),
        &RunOptions::default(),
    )
    .unwrap();
    within(&rep, "srv.utilization", 0.5);
    within(&rep, "srv.wait.mean", 1.0); // rho/(mu-lambda)
    within(&rep, "srv.queue_length.avg", 0.5); // rho^2/(1-rho)
}

#[test]
fn mm1_high_load() {
    let rep = run(
        &mmc(0.8, 1.0, 1, 200_000.0, 10_000.0, 60),
        &RunOptions::default(),
    )
    .unwrap();
    within(&rep, "srv.utilization", 0.8);
    within(&rep, "srv.wait.mean", 4.0);
    within(&rep, "srv.queue_length.avg", 3.2);
}

#[test]
fn mm3_erlang_c() {
    let (lambda, mu, c) = (2.4f64, 1.0f64, 3u32);
    let a = lambda / mu;
    let rho = a / c as f64;
    let mut sum = 0.0;
    let mut term = 1.0;
    for k in 0..c {
        if k > 0 {
            term *= a / k as f64;
        }
        sum += term;
    }
    let ac = term * a / c as f64; // a^c / c!
    let p0 = 1.0 / (sum + ac / (1.0 - rho));
    let pw = ac / (1.0 - rho) * p0;
    let wq = pw / (c as f64 * mu - lambda);
    let rep = run(
        &mmc(lambda, mu, c, 100_000.0, 5_000.0, 50),
        &RunOptions::default(),
    )
    .unwrap();
    within(&rep, "srv.utilization", rho);
    within(&rep, "srv.wait.mean", wq);
    within(&rep, "srv.queue_length.avg", lambda * wq);
}

// ------------------------------------------------------------ determinism, compare

fn same_bits(a: &Report, b: &Report) {
    assert_eq!(a.events, b.events);
    assert_eq!(a.metrics.len(), b.metrics.len());
    for (x, y) in a.metrics.iter().zip(&b.metrics) {
        assert_eq!(x.name, y.name);
        let xb: Vec<u64> = x.per_rep.iter().map(|v| v.to_bits()).collect();
        let yb: Vec<u64> = y.per_rep.iter().map(|v| v.to_bits()).collect();
        assert_eq!(xb, yb, "{}", x.name);
        assert_eq!(x.mean.to_bits(), y.mean.to_bits());
        assert_eq!(
            x.half_width.map(f64::to_bits),
            y.half_width.map(f64::to_bits)
        );
    }
}

#[test]
fn thread_count_independence_and_seeds() {
    let m = mmc(0.7, 1.0, 1, 2000.0, 200.0, 16);
    let o = |t: usize, seed: Option<u64>| RunOptions {
        threads: Some(t),
        seed,
        reps: None,
    };
    let r1 = run(&m, &o(1, None)).unwrap();
    let r2 = run(&m, &o(2, None)).unwrap();
    let r8 = run(&m, &o(8, None)).unwrap();
    same_bits(&r1, &r2);
    same_bits(&r1, &r8);
    same_bits(&r1, &run(&m, &o(3, None)).unwrap());
    let other = run(&m, &o(2, Some(99))).unwrap();
    assert_eq!(other.seed, 99);
    assert_ne!(
        r1.metric("srv.wait.mean").unwrap().per_rep,
        other.metric("srv.wait.mean").unwrap().per_rep
    );
    // replications differ from each other
    let w = &r1.metric("srv.wait.mean").unwrap().per_rep;
    assert!(w[0] != w[1]);
}

#[test]
fn lowest_failing_replication() {
    let mut b = B::new(10.0, 0.0, 12, 5);
    let s1 = b.site();
    let s2 = b.site();
    let inner = Expr::Draw {
        site: s1,
        dist: Dist::Uniform {
            lo: Box::new(n(-1.0)),
            hi: Box::new(n(1.0)),
        },
    };
    let d = Expr::Draw {
        site: s2,
        dist: Dist::Exp {
            mean: Box::new(inner),
        },
    };
    let e = b.emit(Op::Delay(d));
    b.emit(Op::Leave { exit: 0 });
    b.once("s", 0.0, e);
    let o = |t: usize| RunOptions {
        threads: Some(t),
        ..Default::default()
    };
    let e1 = run(&b.m, &o(1)).unwrap_err();
    let e8 = run(&b.m, &o(8)).unwrap_err();
    assert_eq!(e1, e8);
    assert!(e1.rep < 12);
    assert_eq!(e1.line, Some(b.pc_line(e)));
}

#[test]
fn compare_common_random_numbers() {
    let a = mmc(0.7, 1.0 / 0.8, 1, 5_000.0, 500.0, 30);
    let b = mmc(0.7, 1.0 / 0.7, 1, 5_000.0, 500.0, 30);
    let ra = run(&a, &RunOptions::default()).unwrap();
    let rb = run(&b, &RunOptions::default()).unwrap();
    let d = compare(&ra, &rb);
    let w = d.iter().find(|d| d.name == "srv.wait.mean").unwrap();
    let (ha, hb) = (
        ra.metric("srv.wait.mean").unwrap().half_width.unwrap(),
        rb.metric("srv.wait.mean").unwrap().half_width.unwrap(),
    );
    let paired = w.half_width.unwrap();
    assert!(w.diff < 0.0);
    assert!(w.distinguishable);
    assert!(
        paired < 0.5 * (ha * ha + hb * hb).sqrt(),
        "paired {paired} vs {ha}, {hb}"
    );
    close(
        w.diff,
        val(&rb, "srv.wait.mean") - val(&ra, "srv.wait.mean"),
    );
    // identical scenarios are indistinguishable with zero difference
    let same = compare(&ra, &ra);
    assert!(same.iter().all(|d| d.diff == 0.0 && !d.distinguishable));
    // mismatched reps: nothing to pair
    let short = run(
        &a,
        &RunOptions {
            reps: Some(3),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(compare(&ra, &short).is_empty());
}

// -------------------------------------------------------------------- trace

fn tiny() -> B {
    let mut b = B::new(10.0, 0.0, 3, 1);
    let r = b.res("R", 1);
    let e = b.use_for(r, 1, 0.0, n(1.5));
    b.every("c", 1.0, Some(0.0), e, Some(2));
    b
}

#[test]
fn trace_tiny_model() {
    let b = tiny();
    let o = TraceOptions {
        seed: None,
        rep: 0,
        limit: 100,
        from: 0.0,
    };
    let t = trace(&b.m, &o).unwrap();
    let got: Vec<(f64, u64, &str)> = t
        .iter()
        .map(|e| (e.time, e.entity, e.what.as_str()))
        .collect();
    let want = vec![
        (0.0, 1, "arrive"),
        (0.0, 1, "seize R (granted, 1 of 1 busy)"),
        (0.0, 1, "delay 1.5"),
        (1.0, 2, "arrive"),
        (1.0, 2, "seize R (queued, position 1)"),
        (1.5, 1, "release R"),
        (1.5, 2, "granted R after 0.5"),
        (1.5, 1, "leave done"),
        (1.5, 2, "delay 1.5"),
        (3.0, 2, "release R"),
        (3.0, 2, "leave done"),
    ];
    assert_eq!(got, want);
    assert_eq!(t[0].line, b.m.sources[0].line);
    // limit and from
    let t4 = trace(
        &b.m,
        &TraceOptions {
            limit: 4,
            ..o.clone()
        },
    )
    .unwrap();
    assert_eq!(t4.len(), 4);
    assert_eq!(t4[3].what, "arrive");
    let tf = trace(
        &b.m,
        &TraceOptions {
            from: 1.5,
            ..o.clone()
        },
    )
    .unwrap();
    assert_eq!(tf.len(), 6);
    assert_eq!(tf[0].what, "release R");
    assert!(
        trace(&b.m, &TraceOptions { limit: 0, ..o })
            .unwrap()
            .is_empty()
    );
}

#[test]
fn trace_misc_events() {
    let mut b = B::new(100.0, 0.0, 1, 1);
    let r = b.res_cap(
        "cap",
        Capacity::Schedule(Table {
            points: vec![(0.0, 1.0), (2.0, 3.0)],
            period: None,
        }),
        false,
    );
    b.m.attrs.push("size".to_string());
    b.m.records.push("door".to_string());
    let site = b.site();
    let e = b.emit(Op::Set {
        attr: 0,
        value: n(3.0),
    });
    b.emit(Op::Record {
        record: 0,
        value: bin(BinOp::Mul, n(4.2), n(1.0)),
    });
    let br = b.emit(Op::Branch {
        site,
        arms: vec![],
        otherwise: 0,
    });
    let l = b.emit(Op::Seize {
        res: r,
        qty: 1,
        priority: n(0.0),
        maxwait: None,
    });
    b.emit(Op::Leave { exit: 0 });
    if let Op::Branch { otherwise, .. } = &mut b.m.code[br as usize].op {
        *otherwise = l;
    }
    b.once("s", 1.0, e);
    let t = trace(
        &b.m,
        &TraceOptions {
            seed: None,
            rep: 0,
            limit: 100,
            from: 0.0,
        },
    )
    .unwrap();
    let w: Vec<&str> = t.iter().map(|e| e.what.as_str()).collect();
    assert_eq!(
        w,
        vec![
            "arrive",
            "set size = 3",
            "record door = 4.2",
            "branch -> line 4",
            "seize cap (granted, 1 of 1 busy)",
            "leave done",
            "capacity cap 1 -> 3",
        ]
    );
    let cap = t.last().unwrap();
    assert_eq!((cap.entity, cap.time), (0, 2.0));
}

#[test]
fn trace_replays_run() {
    let mut b = B::new(200.0, 0.0, 6, 3);
    b.m.records.push("s".to_string());
    let site = b.site();
    let gap = b.expd(2.0);
    let e = b.emit(Op::Record {
        record: 0,
        value: Expr::Draw {
            site,
            dist: Dist::Exp {
                mean: Box::new(n(1.0)),
            },
        },
    });
    b.emit(Op::Leave { exit: 0 });
    b.src("a", Arrivals::Every { gap, first: None }, e, None, None);
    let rep = run(
        &b.m,
        &RunOptions {
            threads: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    for k in [0u32, 3, 5] {
        let t = trace(
            &b.m,
            &TraceOptions {
                seed: None,
                rep: k,
                limit: 100_000,
                from: 0.0,
            },
        )
        .unwrap();
        let vals: Vec<f64> = t
            .iter()
            .filter_map(|e| e.what.strip_prefix("record s = "))
            .map(|s| s.parse().unwrap())
            .collect();
        let m = rep.metric("s.mean").unwrap().per_rep[k as usize];
        let c = rep.metric("s.count").unwrap().per_rep[k as usize];
        assert_eq!(vals.len() as f64, c);
        let tm = vals.iter().sum::<f64>() / vals.len() as f64;
        assert!((tm - m).abs() < 1e-4, "rep {k}: {tm} vs {m}");
    }
}

// -------------------------------------------------------------------- speed

#[test]
#[ignore]
fn events_per_second() {
    let m = mmc(0.9, 1.0, 1, 2_000_000.0, 0.0, 4);
    let t = std::time::Instant::now();
    let rep = run(
        &m,
        &RunOptions {
            threads: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let secs = t.elapsed().as_secs_f64();
    println!(
        "{} events in {secs:.2}s = {:.2}M events/s per core",
        rep.events,
        rep.events as f64 / secs / 1e6
    );
}
