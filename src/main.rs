//! The `waitline` command line. Hand-rolled argument parsing; the work is in `waitline::app`.

use std::io::{Read, Write};
use waitline::app::{self, Common, Outcome};

const HELP: &str = "waitline: discrete-event simulation from a short text model

usage: waitline <command> [options]

commands:
  run FILE        simulate and print statistics
  check FILE      validate the model, change nothing
  compare FILE    run scenarios (--vary) on shared random numbers, show differences
  trace FILE      event log of one replication
  docs            print the language reference
  mcp             serve the commands over MCP on stdin/stdout

FILE may be - for standard input. `waitline <command> --help` lists a command's options.
exit codes: 0 ok, 1 model errors, 2 bad command line, 3 failed while running
";

const RUN_HELP: &str = "usage: waitline run FILE [options]
  --set NAME=VALUE   override a `let` (repeatable); VALUE is a plain number in the model
                     unit (not only an integer; no unit suffix such as 2h)
  --reps N           replications (default: the model's)
  --seed N           random seed (default: the model's)
  --threads N        worker threads (never changes results)
  --metric NAME      show only this metric, or every metric under this dotted prefix (repeatable)
  --chance 'M OP V'  chance that metric M OP V holds in a replication, with a 95% interval;
                     OP is < <= > >=, V a plain number in the model unit, e.g.
                     --chance 'finish_time > 1560' (repeatable)
  --per-rep          with --json: include every replication's value
  --json             machine-readable output
";

const CHECK_HELP: &str = "usage: waitline check FILE [options]
  --set NAME=VALUE   override a `let` (repeatable); a plain number in the model unit
  --json             machine-readable output
";

const COMPARE_HELP: &str = "usage: waitline compare FILE --vary NAME=V1,V2,... [options]
  --vary NAME=LIST   values: plain numbers in the model unit (no unit suffix), as a comma list
                     and/or inclusive integer ranges A..B (e.g. 1,2.5 or 1..4).
                     Repeat for every combination (first flag varies slowest, max 64).
                     The first combination is the baseline.
  --set NAME=VALUE   override a `let` for all scenarios (repeatable); a plain number in the model unit
  --reps N, --seed N, --threads N, --json   as for run
  --metric NAME      show only this metric, or every metric under this dotted prefix (repeatable)
  --all              show every metric
";

const TRACE_HELP: &str = "usage: waitline trace FILE [options]
  --set NAME=VALUE   override a `let` (repeatable); a plain number in the model unit
  --seed N           random seed (default: the model's)
  --rep N            replication to trace, 0-based (default 0)
  --limit N          maximum events (default 200)
  --from T           skip events before model time T (default 0)
  --json             machine-readable output
";

const SIMPLE_HELP: &str = "usage: waitline docs | waitline mcp\n";

#[derive(Default)]
struct Args {
    file: Option<String>,
    common: Common,
    per_rep: bool,
    vary: Vec<(String, Vec<f64>)>,
    metrics: Vec<String>,
    chance: Vec<String>,
    all: bool,
    rep: u32,
    limit: usize,
    from: f64,
}

fn usage(msg: impl std::fmt::Display) -> Outcome {
    Outcome {
        stderr: format!("waitline: {msg}\n"),
        code: 2,
        ..Outcome::default()
    }
}

fn num<T: std::str::FromStr>(flag: &str, v: &str) -> Result<T, Outcome> {
    v.parse()
        .map_err(|_| usage(format!("{flag}: `{v}` is not a valid number here")))
}

fn finite(flag: &str, v: &str) -> Result<f64, Outcome> {
    let x: f64 = num(flag, v)?;
    if x.is_finite() {
        Ok(x)
    } else {
        Err(usage(format!("{flag}: `{v}` is not a finite number")))
    }
}

fn name_value<'a>(flag: &str, v: &'a str) -> Result<(&'a str, &'a str), Outcome> {
    match v.split_once('=') {
        Some((n, r)) if !n.is_empty() && !r.is_empty() => Ok((n, r)),
        _ => Err(usage(format!("{flag}: expected NAME=VALUE, got `{v}`"))),
    }
}

fn parse_list(v: &str) -> Result<Vec<f64>, Outcome> {
    let mut out = Vec::new();
    for item in v.split(',') {
        if let Some((a, b)) = item.split_once("..") {
            let (a, b): (i64, i64) = (num("--vary", a)?, num("--vary", b)?);
            if a > b || b - a > 64 {
                return Err(usage(format!(
                    "--vary: bad range `{item}` (need A<=B, at most 65 values)"
                )));
            }
            out.extend((a..=b).map(|x| x as f64));
        } else {
            out.push(finite("--vary", item)?);
        }
    }
    Ok(out)
}

/// Flags each subcommand accepts (valued ones end with `=`).
fn allowed(cmd: &str) -> &'static [&'static str] {
    match cmd {
        "run" => &[
            "--set=",
            "--reps=",
            "--seed=",
            "--threads=",
            "--json",
            "--per-rep",
            "--metric=",
            "--chance=",
        ],
        "check" => &["--set=", "--json"],
        "compare" => &[
            "--vary=",
            "--set=",
            "--reps=",
            "--seed=",
            "--threads=",
            "--json",
            "--metric=",
            "--all",
        ],
        "trace" => &[
            "--set=", "--seed=", "--rep=", "--limit=", "--from=", "--json",
        ],
        _ => &[],
    }
}

fn parse(cmd: &str, argv: &[String]) -> Result<Args, Outcome> {
    let mut a = Args {
        limit: 200,
        ..Args::default()
    };
    let ok = allowed(cmd);
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        if arg.len() < 2 || !arg.starts_with('-') {
            if a.file.replace(arg.clone()).is_some() {
                return Err(usage(format!("unexpected extra argument `{arg}`")));
            }
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let takes = if ok.contains(&flag.to_string().as_str()) {
            false
        } else if ok.iter().any(|o| o.strip_suffix('=') == Some(flag)) {
            true
        } else {
            return Err(usage(format!(
                "unknown flag `{flag}` for `waitline {cmd}` (see --help)"
            )));
        };
        let val = if takes {
            match inline.or_else(|| it.next().cloned()) {
                Some(v) => v,
                None => return Err(usage(format!("{flag} needs a value"))),
            }
        } else if inline.is_some() {
            return Err(usage(format!("{flag} takes no value")));
        } else {
            String::new()
        };
        match flag {
            "--json" => a.common.json = true,
            "--per-rep" => a.per_rep = true,
            "--all" => a.all = true,
            "--set" => {
                let (n, v) = name_value(flag, &val)?;
                a.common.sets.push((n.to_string(), finite(flag, v)?));
            }
            "--vary" => {
                let (n, v) = name_value(flag, &val)?;
                a.vary.push((n.to_string(), parse_list(v)?));
            }
            "--metric" => a.metrics.push(val),
            "--chance" => a.chance.push(val),
            "--reps" => {
                let r: u32 = num(flag, &val)?;
                if r == 0 {
                    return Err(usage("--reps must be at least 1"));
                }
                a.common.reps = Some(r);
            }
            "--seed" => {
                let v: u64 = num(flag, &val)?;
                if v > 9007199254740992 {
                    return Err(usage("--seed must be at most 9007199254740992 (2^53)"));
                }
                a.common.seed = Some(v);
            }
            "--threads" => {
                let t: usize = num(flag, &val)?;
                if t == 0 {
                    return Err(usage("--threads must be at least 1"));
                }
                a.common.threads = Some(t);
            }
            "--rep" => a.rep = num(flag, &val)?,
            "--limit" => a.limit = num(flag, &val)?,
            "--from" => a.from = finite(flag, &val)?,
            _ => unreachable!(),
        }
    }
    Ok(a)
}

fn read_source(a: &Args, cmd: &str) -> Result<(String, String), Outcome> {
    let Some(f) = &a.file else {
        return Err(usage(format!(
            "`waitline {cmd}` needs a FILE (or - for stdin)"
        )));
    };
    if f == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| usage(format!("cannot read standard input: {e}")))?;
        return Ok((s, "<stdin>".to_string()));
    }
    std::fs::read_to_string(f)
        .map(|s| (s, f.clone()))
        .map_err(|e| usage(format!("cannot read {f}: {e}")))
}

fn dispatch(args: &[String]) -> Outcome {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Outcome {
            stderr: HELP.to_string(),
            code: 2,
            ..Outcome::default()
        };
    };
    let rest = &args[1..];
    let text = |s: &str| Outcome {
        stdout: s.to_string(),
        ..Outcome::default()
    };
    match cmd {
        "-h" | "--help" | "help" => return text(HELP),
        "-V" | "--version" => return text(&format!("waitline {}\n", env!("CARGO_PKG_VERSION"))),
        "run" | "check" | "compare" | "trace" | "docs" | "mcp" => {}
        _ => return usage(format!("unknown command `{cmd}` (see --help)")),
    }
    if rest.iter().any(|a| a == "-h" || a == "--help") {
        return text(match cmd {
            "run" => RUN_HELP,
            "check" => CHECK_HELP,
            "compare" => COMPARE_HELP,
            "trace" => TRACE_HELP,
            _ => SIMPLE_HELP,
        });
    }
    if matches!(cmd, "docs" | "mcp") {
        if let Some(x) = rest.first() {
            return usage(format!("`waitline {cmd}` takes no arguments, got `{x}`"));
        }
        if cmd == "docs" {
            return text(app::docs());
        }
        std::process::exit(waitline::mcp::serve());
    }
    let a = match parse(cmd, rest) {
        Ok(a) => a,
        Err(o) => return o,
    };
    if cmd == "compare" {
        if a.vary.is_empty() {
            return usage("`waitline compare` needs at least one --vary NAME=V1,V2,...");
        }
        let combos: usize = a.vary.iter().map(|v| v.1.len()).product();
        if combos > 64 {
            return usage(format!(
                "--vary gives {combos} combinations; the limit is 64"
            ));
        }
    }
    let (src, name) = match read_source(&a, cmd) {
        Ok(x) => x,
        Err(o) => return o,
    };
    let c = &a.common;
    match cmd {
        "run" => {
            let c = Common {
                metrics: a.metrics.clone(),
                chance: a.chance.clone(),
                ..c.clone()
            };
            app::run(&src, &name, &c, a.per_rep)
        }
        "check" => app::check(&src, &name, &c.sets, c.json),
        "compare" => app::compare(&src, &name, &a.vary, &a.metrics, a.all, c),
        _ => app::trace(&src, &name, &c.sets, c.seed, a.rep, a.limit, a.from, c.json),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = dispatch(&args);
    let _ = std::io::stdout().write_all(o.stdout.as_bytes());
    let _ = std::io::stderr().write_all(o.stderr.as_bytes());
    std::process::exit(o.code);
}
