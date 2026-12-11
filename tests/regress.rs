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
