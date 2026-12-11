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
    assert!(o.out.starts_with("waitline 0.1.0 | examples/coffee.sim | run 480 min x 20 reps | warmup 0 | seed 1 | times in min\nparams: baristas=1\n"));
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
        (vec!["mcp"], "mcp: not built yet"),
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
