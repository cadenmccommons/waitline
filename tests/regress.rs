//! Regression tests for audited defects. Each compiles model text and runs it.
use std::sync::mpsc;
use std::time::Duration;
use waitline::engine::{self, Report, RunOptions, TraceOptions};
use waitline::lang::{self, Diagnostic};

fn model(src: &str) -> waitline::ir::Model {
    lang::compile(src, &[])
        .unwrap_or_else(|d| panic!("{}", lang::render(&d, src, "t.sim")))
        .0
}

fn run(src: &str) -> Report {
    engine::run(&model(src), &RunOptions::default()).unwrap_or_else(|e| panic!("{}", e.message))
}

/// Run on a thread so a model that never ends fails the test instead of hanging it.
fn run_timeout(src: &'static str) -> Report {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run(src));
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("run did not finish within 10 s")
}

fn val(r: &Report, name: &str) -> f64 {
    r.metric(name)
        .unwrap_or_else(|| panic!("no metric {name}"))
        .mean
}

fn errs(src: &str) -> Vec<Diagnostic> {
    lang::compile(src, &[]).expect_err("expected a compile error")
}

// 1
#[test]
fn attributes_start_at_zero_on_reused_slot() {
    let r = run(
        "arrive c every 1 first 0 limit 5 { record seen = v; set v = 7 }\nrun until done reps 1\n",
    );
    assert_eq!(val(&r, "seen.count"), 5.0);
    assert_eq!(val(&r, "seen.max"), 0.0);
}

// 2
#[test]
fn until_done_ends_with_repeating_schedule_and_stuck_entity() {
    let r = run_timeout(
        "resource r schedule { 0: 1, 1: 1 } repeat 2\n\
         arrive a every 1 limit 1 { seize r; seize r; release r; release r }\n\
         run until done reps 1\n",
    );
    assert_eq!(val(&r, "a.in_system_at_end"), 1.0);
    let w: Vec<_> = r.warnings.iter().filter(|w| w.kind == "stuck").collect();
    assert_eq!(w.len(), 1);
    assert_eq!(
        w[0].message,
        "1 entity was still waiting for r when nothing was left to happen"
    );
}

#[test]
fn until_done_stuck_under_fixed_capacity_warns() {
    let r =
        run("resource r 1\narrive a every 1 limit 3 { seize r; seize r }\nrun until done reps 2\n");
    assert_eq!(val(&r, "a.in_system_at_end"), 3.0);
    let w = r.warnings.iter().find(|w| w.kind == "stuck").unwrap();
    assert!(
        w.message.starts_with("6 entities were still waiting for r"),
        "{}",
        w.message
    );
}

// 3
#[test]
fn negative_zero_priority_does_not_jump_queue() {
    let r = run("resource r 1\n\
         arrive hold every 1 first 0 limit 1 { use r for 10 }\n\
         arrive a every 1 first 1 limit 1 { set p = 0; use r priority p for 1; record a_end = now }\n\
         arrive b every 1 first 2 limit 1 { set p = 0; use r priority -p for 1; record b_end = now }\n\
         run 100 reps 1\n");
    assert_eq!(val(&r, "a_end.mean"), 11.0);
    assert_eq!(val(&r, "b_end.mean"), 12.0);
}

#[test]
fn negative_zero_first_is_not_before_other_time_zero_events() {
    let m = model(
        "let p = 0\n\
         arrive y every 1 first 0 limit 1 { delay 1 }\n\
         arrive z every 1 first -p limit 1 { delay 1 }\n\
         run 10 reps 1\n",
    );
    let t = engine::trace(
        &m,
        &TraceOptions {
            seed: None,
            rep: 0,
            limit: 4,
            from: 0.0,
        },
    )
    .unwrap();
    assert_eq!(t[0].source, 0, "{t:?}");
}

// 4
#[test]
fn single_non_done_label_is_reported() {
    let r = run("arrive a every 1 { leave balked }\nrun 10 reps 2\n");
    assert!(val(&r, "a.left.balked") > 0.0);
    let r = run("arrive a every 1 { leave }\nrun 10 reps 2\n");
    assert!(r.metric("a.left.done").is_none());
}

// 6
fn has_code(src: &str, code: &str, line: u32, col: u32) {
    let d = errs(src);
    assert!(
        d.iter()
            .any(|d| d.code == code && d.line == line && d.col == col),
        "{src}\n{d:#?}"
    );
}

#[test]
fn nonfinite_durations_are_errors() {
    has_code(
        "let x = 1e306d\narrive a every 1 { delay 1 }\nrun 10\n",
        "E054",
        1,
        9,
    );
    has_code("arrive a every 1 { delay 1 }\nrun 1e306d\n", "E054", 2, 5);
    has_code(
        "arrive a every 1 { delay 1 }\nrun 10 warmup 1e306d\n",
        "E054",
        2,
        15,
    );
    has_code(
        "arrive a every 1 until 1e306d { delay 1 }\nrun 10\n",
        "E054",
        1,
        24,
    );
    has_code(
        "resource r schedule { 1e306d: 1 }\narrive a every 1 { delay 1 }\nrun 10\n",
        "E054",
        1,
        23,
    );
    has_code("arrive a every 1 { delay 1e306d }\nrun 10\n", "E054", 1, 26);
}

#[test]
fn nonfinite_set_override_is_error() {
    let src = "let x = 1\narrive a every x { delay 1 }\nrun 10\n";
    assert!(lang::compile(src, &[("x".to_string(), f64::INFINITY)]).is_err());
}

// 7
#[test]
fn finish_time_ignores_capacity_changes() {
    let r = run(
        "resource r schedule { 0: 1, 50: 2 }\narrive a every 1 limit 0 { use r for 1 }\nrun until done reps 1\n",
    );
    assert_eq!(val(&r, "finish_time"), 0.0);
    let r = run(
        "resource r schedule { 0: 1, 50: 2 }\narrive a every 1 first 3 limit 1 { use r for 1 }\nrun until done reps 1\n",
    );
    assert_eq!(val(&r, "finish_time"), 4.0);
}

// 8 (the collision pair is tested in src/engine/rng.rs)

#[test]
fn cli_seed_limit_matches_language() {
    let run = |seed: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_waitline"))
            .args(["run", "examples/coffee.sim", "--reps", "1", "--seed", seed])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap()
    };
    assert_eq!(run("9007199254740992").status.code(), Some(0));
    let o = run("9007199254740993");
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--seed must be at most"));
}

#[test]
fn stale_maxwait_timeout_does_not_move_finish_time() {
    // The second job queues at 0 with a maxwait of 100 and is served at 5, done at 10.
    // Its cancelled timeout at 100 must not count as the finish.
    let src = "resource r 1\narrive j every 0 first 0 limit 2 {\n  use r maxwait 100 { leave gave_up } for 5\n}\nrun until done reps 1\n";
    let (model, _) = waitline::lang::compile(src, &[])
        .unwrap_or_else(|d| panic!("{}", waitline::lang::render(&d, src, "t")));
    let r = waitline::engine::run(
        &model,
        &waitline::engine::RunOptions {
            reps: None,
            seed: None,
            threads: Some(1),
        },
    )
    .unwrap_or_else(|e| panic!("{}", e.message));
    let f = r.metrics.iter().find(|m| m.name == "finish_time").unwrap();
    assert_eq!(f.mean, 10.0);
}

// ---------------------------------------------------------------- audit 2

use waitline::engine::{Budget, Limit, Limits};

fn limited(src: &str, l: Limits, opts: &RunOptions) -> Result<Report, engine::RunError> {
    engine::run_with(&model(src), opts, &Budget::new(l))
}

#[test]
fn reps_above_a_million_is_an_error() {
    let d = errs("arrive a every 1 limit 1 { delay 1 }\nrun until done reps 4000000000\n");
    assert!(d.iter().any(|d| d.message.contains("1000000")), "{d:?}");
    let src = "arrive a every 1 limit 1 { delay 1 }\nrun until done reps 1000000\n";
    assert!(lang::compile(src, &[]).is_ok());
    let m = model("arrive a every 1 limit 1 { delay 1 }\nrun until done\n");
    let e = engine::run(
        &m,
        &RunOptions {
            reps: Some(1_000_001),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(e.message.contains("1000000"), "{}", e.message);
}

#[test]
fn stored_values_are_budgeted() {
    let tight = Limits {
        max_observations: 200_000,
        time_limit: None,
    };
    // waits and times in system pile up
    let e = limited(
        "resource r 1\narrive a every 1 { use r for 0.5 }\nrun 1e12 reps 2\n",
        tight,
        &RunOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(e.limit, Some(Limit::Observations { .. })), "{e:?}");
    // a model that floods the calendar and entity slots
    let e = limited(
        "arrive a every 0 first 0 limit 1e12 { delay 1e12 }\nrun until done reps 1\n",
        tight,
        &RunOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(e.limit, Some(Limit::Observations { .. })), "{e:?}");
    // one entity recording in a loop with no delay
    let e = limited(
        "process p { record x = 1; goto p }\narrive a every 1 limit 1 { goto p }\nrun until done reps 1\n",
        Limits {
            max_observations: 100_000,
            time_limit: None,
        },
        &RunOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(e.limit, Some(Limit::Observations { .. })) || e.message.contains("without time"),
        "{e:?}"
    );
}

#[test]
fn budget_does_not_change_successful_results() {
    let src = "resource r 1\narrive a every 2 { use r for exp(1.5) }\nrun 5000 reps 8\n";
    let go = |t: usize| {
        limited(
            src,
            Limits::default(),
            &RunOptions {
                threads: Some(t),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let (a, b) = (go(1), go(4));
    for (x, y) in a.metrics.iter().zip(&b.metrics) {
        assert_eq!(x.per_rep.len(), y.per_rep.len());
        for (p, q) in x.per_rep.iter().zip(&y.per_rep) {
            assert!(p.to_bits() == q.to_bits(), "{}", x.name);
        }
    }
}

#[test]
fn wall_clock_limit_stops_a_huge_run() {
    let t = std::time::Instant::now();
    let e = limited(
        "arrive a every 1 { delay 1 }\nrun 1e12 reps 3\n",
        Limits {
            max_observations: u64::MAX,
            time_limit: Some(0.3),
        },
        &RunOptions::default(),
    )
    .unwrap_err();
    assert!(t.elapsed().as_secs_f64() < 10.0);
    match &e.limit {
        Some(Limit::Time {
            reps_done, reps, ..
        }) => assert!(reps_done < reps),
        other => panic!("{other:?}"),
    }
}

#[test]
fn until_done_window_ends_at_finish_time() {
    let src = |m: &str| {
        format!(
            "resource g 1\nresource r schedule {{ 0: 1, 1: 1 }} repeat 2\n\
             arrive hold every 0 first 0 limit 1 {{ use g for 5 }}\n\
             arrive wt every 0 first 1 limit 1 {{ use g maxwait {m} {{ leave }} for 1 }}\n\
             arrive stk every 0 first 0 limit 1 {{ seize r; seize r; release r; release r }}\n\
             run until done reps 1\n"
        )
    };
    let (a, b) = (run_timeout_s(src("10")), run_timeout_s(src("1e7")));
    for r in [&a, &b] {
        assert_eq!(val(r, "finish_time"), 6.0);
        assert_eq!(val(r, "stk.wip"), 1.0);
        assert_eq!(val(r, "r.queue_length.avg"), 1.0);
        assert_eq!(val(r, "r.utilization"), 1.0);
    }
    assert_eq!(a.events, b.events);
}

fn run_timeout_s(src: String) -> Report {
    run_timeout(Box::leak(src.into_boxed_str()))
}

#[test]
fn utilization_never_exceeds_one() {
    let r = run(
        "resource r schedule { 0: 3, 1: 1 }\narrive a every 0 first 0 limit 3 { use r for 10 }\nrun until done reps 1\n",
    );
    assert!(
        val(&r, "r.utilization") <= 1.0 + 1e-12,
        "{}",
        val(&r, "r.utilization")
    );
    assert!(val(&r, "r.utilization") > 0.99);
}

#[test]
fn long_else_if_chain_and_sums_compile() {
    let arms = "else if x == 7 { delay 1 } ".repeat(63);
    ok_src(&format!(
        "arrive a every 1 {{ set x = 1; if x == 0 {{ delay 1 }} {arms} }}\nrun 10\n"
    ));
    ok_src(&format!(
        "let a = 1{}\narrive c every a {{ delay 1 }}\nrun 10\n",
        " + 1".repeat(64)
    ));
    // thousands of links: lowering, folding and dropping must not recurse per link
    let big = std::thread::Builder::new()
        .stack_size(1 << 21)
        .spawn(|| {
            let arms = "else if x == 7 { delay 1 } ".repeat(5000);
            let src = format!(
                "arrive a every 1 {{ set x = 1; if x == 0 {{ delay 1 }} {arms} }}\nrun 10\n"
            );
            assert!(lang::compile(&src, &[]).is_ok());
            let sum = format!(
                "let a = 1{}\narrive c every a {{ delay 1 }}\nrun 10\n",
                " + 1".repeat(50_000)
            );
            let (m, _) = lang::compile(&sum, &[]).unwrap();
            assert_eq!(m.params[0].1, 50_001.0);
            // not constant: stays a flat chain in the model, evaluated and dropped without recursion
            let sum = format!(
                "arrive c every 1 {{ set x = 1; set y = x{}; record y = y }}\nrun 3 reps 1\n",
                " + x".repeat(50_000)
            );
            let m = lang::compile(&sum, &[]).unwrap().0;
            let r = engine::run(&m, &RunOptions::default()).unwrap();
            assert_eq!(val(&r, "y.mean"), 50_001.0);
        })
        .unwrap();
    big.join().unwrap();
}

fn ok_src(src: &str) {
    if let Err(d) = lang::compile(src, &[]) {
        panic!("{}", lang::render(&d, src, "t.sim"));
    }
}

#[test]
fn percent_is_percent_before_a_minus() {
    let v = |e: &str| {
        let src = format!("let x = {e}\narrive a every x {{ delay 1 }}\nrun 10\n");
        lang::compile(&src, &[]).unwrap().0.params[0].1
    };
    assert!((v("50% - 10%") - 0.4).abs() < 1e-12);
    assert!((v("50% + 10%") - 0.6).abs() < 1e-12);
    assert_eq!(v("50 % 3"), 2.0);
    assert_eq!(v("50 % (-3)"), 2.0);
    assert!((v("50%*2") - 1.0).abs() < 1e-12);
}

#[test]
fn branch_totalling_100_has_no_fall_through() {
    let src = "arrive a every 1 {\n use r maxwait 3 { branch { 60% { leave x } 40% { leave y } } } for 1\n}\nresource r 1\nrun 20 reps 2\n";
    ok_src(src);
    let r = run("arrive a every 1 { branch { 60% { leave x } 40% { leave y } } }\nrun 20 reps 2\n");
    assert!(r.metric("a.left.done").is_none(), "phantom done label");
    assert!(r.metric("a.left.x").is_some());
    // 99.9999999999% is the same within the compiler's tolerance
    ok_src(
        "arrive a every 1 {\n use r maxwait 3 { branch { 33.3333333333% { leave x } 33.3333333333% { leave y } 33.3333333334% { leave } } } for 1\n}\nresource r 1\nrun 20\n",
    );
    // under 100% it can still fall through, so the block is rejected
    assert!(lang::compile("arrive a every 1 {\n use r maxwait 3 { branch { 60% { leave x } 30% { leave y } } } for 1\n}\nresource r 1\nrun 20\n", &[]).is_err());
}

#[test]
fn zero_rate_stretch_is_skipped() {
    let r = run_timeout("arrive a rate { 0: 0, 1e9: 2 } { delay 1 }\nrun 1000000100 reps 1\n");
    assert!(val(&r, "a.arrived") > 100.0);
}

#[test]
fn trace_from_does_not_scan_the_queue_per_event() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let m = model("resource r 1\narrive a every 0.005 { use r for 1e9 }\nrun 800 reps 1\n");
        let t = engine::trace(
            &m,
            &TraceOptions {
                seed: None,
                rep: 0,
                limit: 10,
                from: 1e9,
            },
        );
        let _ = tx.send(t.map(|v| v.len()));
    });
    let n = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("trace --from scanned the queue for every event");
    assert_eq!(n.unwrap(), 0);
}

#[test]
fn diagnostics_past_the_cap_are_cheap() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut src = String::new();
        for i in 0..3000 {
            src += &format!("let name{i} = {i}\n");
        }
        src += "arrive a every 1 {\n";
        for i in 0..40_000 {
            src += &format!("  delay nme{i}\n");
        }
        src += "}\nrun 10\n";
        let t = std::time::Instant::now();
        let d = lang::compile(&src, &[]).unwrap_err();
        let _ = tx.send((d.len(), t.elapsed().as_secs_f64()));
    });
    let (n, secs) = rx.recv_timeout(Duration::from_secs(60)).expect("too slow");
    assert!(n <= 2001, "{n}");
    assert!(secs < 5.0, "{secs}");
}
