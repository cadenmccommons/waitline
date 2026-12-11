//! Drives the real `waitline` binary.

use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

struct Out {
    out: String,
    err: String,
    code: i32,
}

fn wl_in(args: &[&str], stdin: Option<&str>) -> Out {
    let mut c = Command::new(env!("CARGO_BIN_EXE_waitline"));
    c.args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut ch = c.spawn().unwrap();
    if let Some(s) = stdin {
        ch.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    }
    let o = ch.wait_with_output().unwrap();
    Out {
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
        code: o.status.code().unwrap(),
    }
}

fn wl(args: &[&str]) -> Out {
    wl_in(args, None)
}

fn js(o: &Out) -> Value {
    serde_json::from_str(&o.out).unwrap_or_else(|e| panic!("bad json ({e}): {}", o.out))
}

const COFFEE: &str = "examples/coffee.sim";

/// A branch, records, a schedule, maxwait and `run until done`.
const CLINIC: &str = "unit min
let docs = 2
resource nurse schedule { 0: 1, 120: 2 } repeat 480
resource doctor docs
arrive patient every exp(6) limit 40 {
  use nurse for tri(2, 4, 8)
  record door = age
  branch {
    25% { goto urgent }
    10% { leave left_early }
    else { use doctor maxwait 20 { leave reneged } for exp(12) }
  }
}
process urgent { use doctor priority -1 for exp(25) }
run until done reps 30
";

fn golden(name: &str, args: &[&str]) {
    let o = wl(args);
    assert_eq!(o.code, 0, "{}", o.err);
    let want = std::fs::read_to_string(format!(
        "{}/tests/golden/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert_eq!(o.out, want);
}

#[test]
fn golden_run() {
    golden("coffee_run.txt", &["run", COFFEE, "--reps", "50"]);
}

#[test]
fn golden_compare() {
    golden(
        "coffee_compare.txt",
        &["compare", COFFEE, "--vary", "baristas=1,2", "--reps", "50"],
    );
}

#[test]
fn golden_trace() {
    golden("coffee_trace.txt", &["trace", COFFEE, "--limit", "15"]);
}

#[test]
fn threads_do_not_change_bytes() {
    for args in [
        vec!["run", COFFEE, "--reps", "40"],
        vec!["run", COFFEE, "--reps", "40", "--json", "--per-rep"],
        vec!["compare", COFFEE, "--vary", "baristas=1..3", "--reps", "40"],
    ] {
        let mut a1 = args.clone();
        a1.extend(["--threads", "1"]);
        let mut a8 = args.clone();
        a8.extend(["--threads", "8"]);
        assert_eq!(wl(&a1).out, wl(&a8).out, "{args:?}");
    }
}

#[test]
fn run_text_shape() {
    let o = wl(&["run", COFFEE, "--reps", "20"]);
    assert_eq!(o.code, 0);
    assert!(o.out.starts_with("waitline 0.1.0 | examples/coffee.sim | run 480 min x 20 reps | warmup 0 | seed 1 | times in min | ± = 95% CI\nparams: baristas=1\n"));
    for s in [
        "customer\n",
        "barista (capacity 1)\n",
        "utilization ",
        "time in system  mean ",
    ] {
        assert!(o.out.contains(s), "{s}");
    }
    assert!(!o.out.contains('e') || !o.out.contains("e+"));
}

#[test]
fn run_clinic_all_sections() {
    let o = wl_in(&["run", "-"], Some(CLINIC));
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("run until done x 30 reps"));
    assert!(!o.out.contains("warmup"));
    assert!(o.out.contains("nurse (capacity scheduled)"));
    assert!(o.out.contains("doctor (capacity 2)"));
    assert!(o.out.contains("\nrecords\n  door  n "));
    assert!(o.out.contains("\nfinish time  mean "));
    assert!(o.out.contains(" (done "), "{}", o.out);
    assert!(o.out.starts_with("waitline 0.1.0 | <stdin> |"));
}

#[test]
fn stdin_matches_file() {
    let src = std::fs::read_to_string(format!("{}/{COFFEE}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let a = wl_in(&["run", "-", "--reps", "10"], Some(&src));
    let b = wl(&["run", COFFEE, "--reps", "10"]);
    assert_eq!(a.code, 0);
    assert_eq!(a.out.replace("<stdin>", COFFEE), b.out);
}

#[test]
fn set_changes_results() {
    let a = wl(&["run", COFFEE, "--reps", "10", "--json"]);
    let b = wl(&[
        "run",
        COFFEE,
        "--reps",
        "10",
        "--json",
        "--set",
        "baristas=2",
    ]);
    let (a, b) = (js(&a), js(&b));
    assert_eq!(b["params"]["baristas"], 2.0);
    let u = |v: &Value| {
        v["metrics"]["barista.utilization"]["mean"]
            .as_f64()
            .unwrap()
    };
    assert!(u(&b) < u(&a) * 0.7);
}

#[test]
fn unknown_set_is_model_error() {
    let o = wl(&["run", COFFEE, "--set", "nope=1"]);
    assert_eq!(o.code, 1);
    assert!(o.out.is_empty());
    assert!(o.err.contains("nope"), "{}", o.err);
    let o = wl(&["run", COFFEE, "--set", "nope=1", "--json"]);
    assert_eq!(o.code, 1);
    let v = js(&o);
    assert_eq!(v["ok"], false);
    assert!(
        v["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("nope")
    );
}

#[test]
fn run_json_fields_and_order() {
    let o = wl(&["run", COFFEE, "--reps", "12", "--json"]);
    assert_eq!(o.code, 0);
    let v = js(&o);
    for k in [
        "waitline", "model", "unit", "reps", "seed", "length", "warmup", "events", "params",
        "metrics", "warnings",
    ] {
        assert!(v.get(k).is_some(), "{k}");
    }
    assert_eq!(v["reps"], 12);
    assert_eq!(v["length"], 480.0);
    let m = &v["metrics"]["customer.wip"];
    for k in ["mean", "half_width", "min", "max", "n"] {
        assert!(m.get(k).is_some(), "{k}");
    }
    assert!(m.get("per_rep").is_none());
    // Metric order in JSON equals the order of first appearance in the text output.
    let names: Vec<&str> = v["metrics"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(names[0], "customer.arrived");
    assert_eq!(names[1], "customer.left");
    assert!(
        names.iter().position(|n| *n == "customer.wip")
            < names.iter().position(|n| *n == "barista.utilization")
    );
    let text = wl(&["run", COFFEE, "--reps", "12"]).out;
    let pos = |s: &str| text.find(s).unwrap();
    assert!(
        pos("arrived") < pos("time in system")
            && pos("time in system") < pos("utilization")
            && pos("utilization") < pos("served")
    );
    let p = js(&wl(&["run", COFFEE, "--reps", "12", "--json", "--per-rep"]));
    assert_eq!(
        p["metrics"]["customer.wip"]["per_rep"]
            .as_array()
            .unwrap()
            .len(),
        12
    );
}

#[test]
fn json_nonfinite_is_null() {
    // Nothing waits, so wait percentiles have no observations: NaN -> null.
    let m = "resource r 1\narrive a every 1000 first 0 limit 1 { use r for 1 }\nrun 10 reps 3\n";
    let o = wl_in(&["run", "-", "--json"], Some(m));
    let v = js(&o);
    assert!(v["metrics"]["a.time_in_system.count"]["mean"].is_number());
    let o2 = wl_in(
        &["run", "-", "--json"],
        Some("resource r 1\narrive a every 1000 { use r for 1 }\nrun 10 reps 3\n"),
    );
    let v2 = js(&o2);
    assert!(v2["metrics"]["a.time_in_system.mean"]["mean"].is_null());
}

#[test]
fn check_ok_and_json() {
    let o = wl(&["check", COFFEE]);
    assert_eq!(o.code, 0);
    assert!(
        o.out
            .starts_with("ok: 1 resource, 1 arrival, 0 processes, "),
        "{}",
        o.out
    );
    assert!(o.out.trim_end().ends_with("run 480 min x 1000 reps"));
    let v = js(&wl(&["check", COFFEE, "--json"]));
    assert_eq!(v["ok"], true);
    assert_eq!(v["summary"]["resources"], 1);
    assert_eq!(v["summary"]["reps"], 1000);
    assert!(v["diagnostics"].as_array().unwrap().is_empty());
}

#[test]
fn check_errors_and_warnings() {
    let bad = "resource r 1\narrive a every exp(1) { use r for exp(x) }\nrun 10 reps 3\n";
    let o = wl_in(&["check", "-"], Some(bad));
    assert_eq!(o.code, 1);
    assert!(o.out.is_empty());
    assert!(
        o.err.contains("error[") && o.err.contains("<stdin>:2:"),
        "{}",
        o.err
    );
    let v = js(&wl_in(&["check", "-", "--json"], Some(bad)));
    assert_eq!(v["ok"], false);
    let d = &v["diagnostics"][0];
    for k in ["severity", "code", "message", "line", "col", "len", "help"] {
        assert!(d.get(k).is_some(), "{k}");
    }
    assert_eq!(d["severity"], "error");
    // few_reps is a warning at run time; compile warnings (if any) go to stderr in text mode.
    let o = wl_in(
        &["run", "-", "--reps", "3"],
        Some("resource r 1\narrive a every 5 { use r for 1 }\nrun 100\n"),
    );
    assert_eq!(o.code, 0);
    assert!(o.out.contains("\nwarnings\n  few_reps: "));
}

#[test]
fn runtime_failure_code_3() {
    let m = "resource r 1\narrive a every 1 { release r }\nrun 10 reps 3\n";
    let o = wl_in(&["run", "-"], Some(m));
    assert_eq!(o.code, 3);
    assert!(o.out.is_empty());
    assert!(o.err.starts_with("error: "), "{}", o.err);
    assert!(
        o.err.contains(" --> <stdin>:2 (replication 0, time 1)"),
        "{}",
        o.err
    );
    assert!(o.err.contains("| arrive a every 1 { release r }"));
    let v = js(&wl_in(&["run", "-", "--json"], Some(m)));
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["line"], 2);
    assert_eq!(v["error"]["rep"], 0);
    assert!(v["error"]["message"].is_string() && v["error"]["time"].is_number());
    assert_eq!(wl_in(&["trace", "-"], Some(m)).code, 3);
}

#[test]
fn usage_errors_code_2() {
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec![], "usage"),
        (vec!["frobnicate"], "unknown command"),
        (vec!["run"], "needs a FILE"),
        (vec!["run", COFFEE, "--bogus"], "unknown flag `--bogus`"),
        (vec!["run", COFFEE, "--reps"], "needs a value"),
        (vec!["run", COFFEE, "--reps", "x"], "--reps"),
        (vec!["run", COFFEE, "--reps", "0"], "at least 1"),
        (vec!["run", COFFEE, "--set", "baristas"], "NAME=VALUE"),
        (
            vec!["run", COFFEE, "--set", "baristas=two"],
            "not a valid number",
        ),
        (
            vec!["run", "no/such/file.sim"],
            "cannot read no/such/file.sim",
        ),
        (vec!["run", COFFEE, "extra"], "extra argument"),
        (vec!["compare", COFFEE], "--vary"),
        (
            vec![
                "compare",
                COFFEE,
                "--vary",
                "baristas=1..9",
                "--vary",
                "baristas=1..9",
            ],
            "limit is 64",
        ),
        (
            vec!["compare", COFFEE, "--vary", "baristas=3..1"],
            "bad range",
        ),
        (
            vec![
                "compare",
                COFFEE,
                "--vary",
                "baristas=1,2",
                "--metric",
                "nothing.here",
            ],
            "no metric matches",
        ),
        (vec!["docs", "x"], "no arguments"),
        (vec!["mcp", "x"], "no arguments"),
    ];
    for (args, msg) in cases {
        let o = wl(&args);
        assert_eq!(o.code, 2, "{args:?}: {}", o.err);
        assert!(o.err.contains(msg), "{args:?}: {}", o.err);
        assert!(o.out.is_empty(), "{args:?}");
    }
}

#[test]
fn compare_one_vary() {
    let o = wl(&["compare", COFFEE, "--vary", "baristas=1,2", "--reps", "30"]);
    assert_eq!(o.code, 0);
    assert!(o.out.contains("compare 2 scenarios"));
    assert!(o.out.contains("A: baristas=1 (baseline)\nB: baristas=2\n"));
    assert!(o.out.contains("barista.utilization"));
    assert!(o.out.contains("B-A"));
    assert!(o.out.contains("* difference is distinguishable"));
    let v = js(&wl(&[
        "compare",
        COFFEE,
        "--vary",
        "baristas=1,2",
        "--reps",
        "30",
        "--json",
    ]));
    assert_eq!(v["scenarios"].as_array().unwrap().len(), 2);
    assert_eq!(v["scenarios"][1]["label"], "B");
    assert_eq!(v["scenarios"][1]["params"]["baristas"], 2.0);
    let m = &v["metrics"][0];
    assert!(m["name"].is_string());
    assert_eq!(m["values"].as_array().unwrap().len(), 2);
    assert!(m["diffs"][0].is_null());
    for k in ["diff", "half_width", "distinguishable"] {
        assert!(m["diffs"][1].get(k).is_some(), "{k}");
    }
}

#[test]
fn compare_range_and_two_varies() {
    let o = wl(&["compare", COFFEE, "--vary", "baristas=1..3", "--reps", "20"]);
    assert_eq!(o.code, 0);
    assert!(o.out.contains("compare 3 scenarios"));
    assert!(o.out.contains("C-A"));
    let o = wl_in(
        &[
            "compare", "-", "--vary", "docs=1,2", "--vary", "dd=5,6,7", "--reps", "20", "--json",
        ],
        Some(&CLINIC.replace("let docs = 2", "let docs = 2\nlet dd = 5")),
    );
    assert_eq!(o.code, 0, "{}", o.err);
    let v = js(&o);
    let sc = v["scenarios"].as_array().unwrap();
    assert_eq!(sc.len(), 6);
    let p: Vec<(f64, f64)> = sc
        .iter()
        .map(|s| {
            (
                s["params"]["docs"].as_f64().unwrap(),
                s["params"]["dd"].as_f64().unwrap(),
            )
        })
        .collect();
    // First flag varies slowest.
    assert_eq!(
        p,
        [(1., 5.), (1., 6.), (1., 7.), (2., 5.), (2., 6.), (2., 7.)]
    );
}

#[test]
fn compare_metric_selection() {
    let base = ["compare", COFFEE, "--vary", "baristas=1,2", "--reps", "10"];
    let with = |extra: &[&str]| {
        let mut a = base.to_vec();
        a.extend(extra);
        wl(&a).out
    };
    let one = with(&["--metric", "barista.wait.p90"]);
    assert!(one.contains("barista.wait.p90") && !one.contains("barista.utilization"));
    let prefix = with(&["--metric", "barista.wait"]);
    assert!(prefix.contains("barista.wait.p50") && prefix.contains("barista.wait.mean"));
    assert!(with(&["--all"]).contains("customer.in_system_at_end"));
    assert!(!with(&[]).contains("customer.in_system_at_end"));
}

#[test]
fn compare_scenario_failure_names_scenario() {
    let o = wl(&["compare", COFFEE, "--vary", "nope=1,2"]);
    assert_eq!(o.code, 1);
    assert!(o.err.starts_with("scenario A (nope=1):"), "{}", o.err);
    let m = "let x = 1\nresource r 1\narrive a every 1 { if x > 1 { release r } }\nrun 10 reps 3\n";
    let o = wl_in(&["compare", "-", "--vary", "x=1,2"], Some(m));
    assert_eq!(o.code, 3);
    assert!(o.err.starts_with("scenario B (x=2):"), "{}", o.err);
    let v = js(&wl_in(
        &["compare", "-", "--vary", "x=1,2", "--json"],
        Some(m),
    ));
    assert_eq!(v["scenario"]["label"], "B");
}

#[test]
fn trace_text_and_json() {
    let o = wl(&["trace", COFFEE, "--limit", "5"]);
    assert_eq!(o.code, 0);
    assert_eq!(o.out.lines().count(), 6);
    assert!(o.out.lines().nth(1).unwrap().starts_with("t="));
    let later = wl(&[
        "trace", COFFEE, "--limit", "3", "--from", "100", "--rep", "2", "--seed", "9",
    ]);
    assert!(later.out.contains("trace replication 2 | seed 9"));
    let first_t: f64 = later.out.lines().nth(1).unwrap()[2..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(first_t >= 100.0);
    let v = js(&wl(&["trace", COFFEE, "--limit", "4", "--json"]));
    let ev = v["events"].as_array().unwrap();
    assert_eq!(ev.len(), 4);
    for k in ["time", "entity", "source", "line", "what"] {
        assert!(ev[0].get(k).is_some(), "{k}");
    }
    assert_eq!(ev[0]["source"], "customer");
    assert_eq!(v["rep"], 0);
}

#[test]
fn docs_help_version() {
    let d = wl(&["docs"]);
    assert_eq!(d.code, 0);
    assert!(d.out.starts_with("# waitline language reference"));
    let h = wl(&["--help"]);
    assert_eq!(h.code, 0);
    assert!(h.out.contains("usage: waitline <command>"));
    for c in ["run", "check", "compare", "trace"] {
        let h = wl(&[c, "--help"]);
        assert_eq!(h.code, 0);
        assert!(
            h.out.starts_with(&format!("usage: waitline {c} FILE")),
            "{c}"
        );
    }
    assert!(wl(&["compare", "-h"]).out.contains("--metric"));
    let v = wl(&["-V"]);
    assert_eq!(v.out, "waitline 0.1.0\n");
    assert_eq!(wl(&["--version"]).out, v.out);
}

#[test]
fn run_metric_selection() {
    let o = wl(&[
        "run",
        COFFEE,
        "--reps",
        "20",
        "--metric",
        "barista.utilization",
        "--metric",
        "customer.left",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let lines: Vec<&str> = o.out.lines().collect();
    assert_eq!(lines.len(), 3, "{}", o.out);
    assert!(
        lines[1].starts_with("barista.utilization  mean ")
            || lines[2].starts_with("barista.utilization  mean ")
    );
    assert!(o.out.contains("  (20 replications)"));
    let o = wl(&[
        "run", COFFEE, "--reps", "20", "--metric", "barista", "--json",
    ]);
    let v = js(&o);
    let keys: Vec<&String> = v["metrics"].as_object().unwrap().keys().collect();
    assert!(
        !keys.is_empty() && keys.iter().all(|k| k.starts_with("barista.")),
        "{keys:?}"
    );
    for cmd in ["run", "compare"] {
        let mut a = vec![cmd, COFFEE, "--metric", "barista.utilisation"];
        if cmd == "compare" {
            a.extend(["--vary", "baristas=1,2"]);
        }
        let o = wl(&a);
        assert_eq!(o.code, 2);
        assert!(
            o.err.contains("did you mean barista.utilization"),
            "{}",
            o.err
        );
        assert!(o.err.contains("waitline run FILE --json"));
    }
}

const BATCH: &str = "resource packer 2
arrive order every 0 first 0 limit 50 { use packer for uniform(2, 4) }
run until done reps 200
";

#[test]
fn run_chance_text_json_and_spread() {
    let o = wl_in(
        &[
            "run",
            "-",
            "--chance",
            "finish_time > 50",
            "--chance",
            "finish_time <= 0",
        ],
        Some(BATCH),
    );
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        o.out.contains("\nchance\n  finish_time > 50: "),
        "{}",
        o.out
    );
    assert!(
        o.out.contains("  finish_time <= 0: 0 (95% CI 0 to "),
        "{}",
        o.out
    );
    assert!(o.out.contains(" of 200 replications)"));
    let l = o
        .out
        .lines()
        .find(|l| l.starts_with("finish time"))
        .unwrap();
    for w in [
        "mean ", " ±", "  p5 ", "  p50 ", "  p95 ", "  min ", "  max ",
    ] {
        assert!(l.contains(w), "{l}");
    }
    let o = wl_in(
        &["run", "-", "--json", "--chance", "finish_time>=0"],
        Some(BATCH),
    );
    let v = js(&o);
    let c = &v["chance"][0];
    assert_eq!(
        (c["metric"].as_str(), c["op"].as_str()),
        (Some("finish_time"), Some(">="))
    );
    assert_eq!(
        (c["count"].as_u64(), c["n"].as_u64()),
        (Some(200), Some(200))
    );
    assert_eq!(c["p"].as_f64(), Some(1.0));
    assert!(c["low"].as_f64().unwrap() > 0.98 && c["high"].as_f64() == Some(1.0));
    assert_eq!(c["condition"], "finish_time >= 0");
    let a = &v["metrics"]["finish_time"]["across_reps"];
    let (p5, p50, p95) = (
        a["p5"].as_f64().unwrap(),
        a["p50"].as_f64().unwrap(),
        a["p95"].as_f64().unwrap(),
    );
    assert!(p5 <= p50 && p50 <= p95 && p5 > 0.0);
    assert!(
        v["metrics"]["packer.utilization"]
            .get("across_reps")
            .is_none()
    );
}

#[test]
fn chance_usage_errors() {
    for bad in [
        "finish_time",
        "finish_time > x",
        "> 5",
        "finish_time = 5",
        "finish_time > inf",
    ] {
        let o = wl_in(&["run", "-", "--chance", bad], Some(BATCH));
        assert_eq!(o.code, 2, "{bad}");
        assert!(o.err.contains("METRIC OP VALUE"), "{bad}: {}", o.err);
    }
    let o = wl_in(&["run", "-", "--chance", "finish_tim > 5"], Some(BATCH));
    assert_eq!(o.code, 2);
    assert!(o.err.contains("did you mean finish_time"), "{}", o.err);
}

#[test]
fn help_mentions_new_flags() {
    let o = wl(&["run", "--help"]);
    for w in ["--metric", "--chance", "plain number"] {
        assert!(o.out.contains(w), "{w}");
    }
    assert!(wl(&["compare", "--help"]).out.contains("plain numbers"));
}

// ---------------------------------------------------------------- audit 2

const FLOOD: &str = "arrive a every 1 { delay 1 }\nrun 1e12 reps 3\n";

#[test]
fn reps_limit_everywhere() {
    let o = wl_in(
        &["run", "-"],
        Some("arrive a every 1 limit 1 { delay 1 }\nrun until done reps 4000000000\n"),
    );
    assert_eq!(o.code, 1);
    assert!(o.err.contains("1000000"), "{}", o.err);
    let o = wl(&["run", COFFEE, "--reps", "1000001"]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("1000000"), "{}", o.err);
}

#[test]
fn observation_budget_stops_a_run() {
    let o = wl_in(&["run", "-", "--max-observations", "100000"], Some(FLOOD));
    assert_eq!(o.code, 3, "{}", o.err);
    assert!(o.err.contains("--max-observations"), "{}", o.err);
    assert!(o.err.contains("fewer replications"), "{}", o.err);
    let o = wl_in(
        &["run", "-", "--max-observations", "100000", "--json"],
        Some(FLOOD),
    );
    assert_eq!(o.code, 3);
    assert_eq!(js(&o)["ok"], false);
    // the default is generous: a normal run is not affected
    assert_eq!(wl(&["run", COFFEE, "--reps", "20"]).code, 0);
    assert_eq!(wl(&["run", COFFEE, "--max-observations", "0"]).code, 2);
}

#[test]
fn time_limit_stops_run_compare_and_trace() {
    let big = "let n = 1\narrive a every n { delay 1 }\nrun 1e12 reps 3\n";
    let t = std::time::Instant::now();
    for args in [
        vec!["run", "-", "--time-limit", "0.3"],
        vec!["compare", "-", "--vary", "n=1,2", "--time-limit", "0.3"],
        vec!["trace", "-", "--from", "1e11", "--time-limit", "0.3"],
    ] {
        let o = wl_in(
            &[&args[..], &["--max-observations", "4000000000"]].concat(),
            Some(big),
        );
        assert_eq!(o.code, 3, "{args:?}: {}", o.err);
        assert!(o.err.contains("time limit"), "{}", o.err);
        assert!(o.err.contains("--time-limit"), "{}", o.err);
    }
    assert!(t.elapsed().as_secs_f64() < 30.0);
    let o = wl_in(&["run", "-", "--time-limit", "0"], Some(big));
    assert_eq!(o.code, 2);
    let o = wl(&["run", COFFEE, "--reps", "20", "--time-limit", "30"]);
    assert_eq!(o.code, 0);
}

#[test]
fn vary_arithmetic_is_checked() {
    for v in [
        "n=-9223372036854775808..9223372036854775807",
        "n=0..9223372036854775807",
        "n=9223372036854775800..9223372036854775807",
    ] {
        let o = wl(&["compare", COFFEE, "--vary", v]);
        assert_eq!(o.code, 2, "{v}: {}", o.err);
        assert!(!o.err.contains("panicked"), "{}", o.err);
    }
    let mut a = vec!["compare", COFFEE];
    let flags: Vec<String> = (0..64).map(|i| format!("n{i}=1,2")).collect();
    for f in &flags {
        a.extend(["--vary", f]);
    }
    let o = wl(&a);
    assert_eq!(o.code, 2, "{}", o.err);
    assert!(o.err.contains("64"), "{}", o.err);
    let o = wl(&[
        "compare",
        COFFEE,
        "--vary",
        "baristas=1,2",
        "--vary",
        "baristas=3",
    ]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("twice"), "{}", o.err);
}

#[test]
fn compare_labels_keep_full_precision() {
    let src =
        "let x = 0.123456789\narrive a every exp(1) { delay x }\nresource r 1\nrun 100 reps 5\n";
    let o = wl_in(&["compare", "-", "--vary", "x=0.123456789,0.2"], Some(src));
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("A: x=0.123456789 (baseline)"), "{}", o.out);
    let o = wl_in(&["run", "-", "--reps", "2"], Some(src));
    assert!(o.out.contains("params: x=0.123456789\n"), "{}", o.out);
}

#[test]
fn only_regular_files_up_to_8_mib() {
    let o = wl(&["run", "/dev/zero"]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("regular file"), "{}", o.err);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let fifo = dir.join("wl.fifo");
    let _ = std::fs::remove_file(&fifo);
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let o = wl(&["run", fifo.to_str().unwrap()]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("regular file"), "{}", o.err);
    let big = dir.join("wl_big.sim");
    std::fs::write(&big, format!("#{}\n", "x".repeat(9 << 20))).unwrap();
    let o = wl(&["check", big.to_str().unwrap()]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("8 MiB"), "{}", o.err);
    let o = wl(&["check", dir.to_str().unwrap()]);
    assert_eq!(o.code, 2);
}

#[test]
fn per_rep_needs_json() {
    let o = wl(&["run", COFFEE, "--per-rep"]);
    assert_eq!(o.code, 2);
    assert!(o.err.contains("--json"), "{}", o.err);
    assert_eq!(
        wl(&["run", COFFEE, "--per-rep", "--json", "--reps", "3"]).code,
        0
    );
}

#[test]
fn override_errors_have_no_source_snippet() {
    for args in [
        vec!["run", COFFEE, "--set", "nope=1"],
        vec!["check", COFFEE, "--set", "baristas=1", "--set", "bars=2"],
    ] {
        let o = wl(&args);
        assert_eq!(o.code, 1, "{}", o.err);
        assert!(o.err.contains("names no `let`"), "{}", o.err);
        assert!(
            !o.err.contains("-->") && !o.err.contains('^') && !o.err.contains(" | "),
            "{}",
            o.err
        );
    }
}

#[test]
fn until_done_warmup_has_its_own_error() {
    let o = wl_in(
        &["check", "-"],
        Some("arrive a every 1 limit 1 { delay 1 }\nrun until done warmup 5\n"),
    );
    assert_eq!(o.code, 1);
    assert!(
        o.err
            .contains("`warmup` cannot be used with `run until done`"),
        "{}",
        o.err
    );
}

#[test]
fn chance_recipe_gives_a_real_probability() {
    let src = "resource packer 1\narrive order every 0 first 0 limit 500 { use packer for uniform(2, 4) }\nrun until done reps 2000\n";
    let o = wl_in(
        &["run", "-", "--json", "--chance", "finish_time > 1510"],
        Some(src),
    );
    assert_eq!(o.code, 0, "{}", o.err);
    let c = &js(&o)["chance"][0];
    let (k, n) = (c["count"].as_u64().unwrap(), c["n"].as_u64().unwrap());
    assert!(k > 0 && k < n, "{k} of {n}");
    let doc = wl(&["docs"]).out;
    assert!(doc.contains("finish_time > 1510") && !doc.contains("finish_time > 1560"));
}

#[test]
fn reference_lists_every_flag() {
    let doc = wl(&["docs"]).out;
    for f in [
        "--threads",
        "--per-rep",
        "--all",
        "--metric",
        "--time-limit",
        "--max-observations",
        "across_reps",
    ] {
        assert!(doc.contains(f), "{f}");
    }
}

#[test]
fn compare_marks_differences_over_fewer_replications() {
    let src = "let p = 50\narrive a every 1 limit 1 { if uniform(0, 100) < p { record x = 1 } }\nrun until done reps 40\n";
    let o = wl_in(&["compare", "-", "--vary", "p=50,60", "--json"], Some(src));
    assert_eq!(o.code, 0, "{}", o.err);
    let m = js(&o)["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "x.mean")
        .unwrap()
        .clone();
    let n = m["diffs"][1]["n"].as_u64().unwrap();
    assert!(n > 2 && n < 40, "{n}");
    let o = wl_in(&["compare", "-", "--vary", "p=50,60"], Some(src));
    let row = o.out.lines().find(|l| l.starts_with("x.mean")).unwrap();
    assert!(row.contains('*'), "{row}");
    assert!(
        o.out
            .contains("uses only the replications where both scenarios have a value"),
        "{}",
        o.out
    );
}
