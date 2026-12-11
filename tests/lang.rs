use waitline::ir::*;
use waitline::lang::{Diagnostic, Severity, compile, render};

fn ok(src: &str) -> Model {
    match compile(src, &[]) {
        Ok((m, _)) => m,
        Err(d) => panic!("{}", render(&d, src, "t.sim")),
    }
}

fn diags(src: &str) -> Vec<Diagnostic> {
    match compile(src, &[]) {
        Ok((_, w)) => w,
        Err(d) => d,
    }
}

/// A one-line body inside a tiny model: the body is on line 3, starting at column 3.
fn m(body: &str) -> String {
    format!("resource r 1\narrive a every 5 {{\n  {body}\n}}\nrun 100\n")
}

fn has(src: &str, code: &str, line: u32, col: u32) {
    let d = diags(src);
    assert!(
        d.iter()
            .any(|d| d.code == code && d.line == line && d.col == col),
        "expected {code} at {line}:{col} in\n{src}\ngot {d:#?}"
    );
}

fn err_m(body: &str, code: &str, col: u32) {
    let src = m(body);
    has(&src, code, 3, col);
    assert!(compile(&src, &[]).is_err(), "{body}");
}

fn err_at(src: &str, code: &str, line: u32, col: u32) {
    has(src, code, line, col);
    assert!(compile(src, &[]).is_err(), "{src}");
}

fn warn_at(src: &str, code: &str, line: u32, col: u32) {
    has(src, code, line, col);
    assert!(compile(src, &[]).is_ok(), "{src}");
}

fn num(v: f64) -> Expr {
    Expr::Num(v)
}

fn ops(model: &Model) -> Vec<Op> {
    model.code.iter().map(|i| i.op.clone()).collect()
}

fn seize(res: u16, qty: u32) -> Op {
    Op::Seize {
        res,
        qty,
        priority: num(0.0),
        maxwait: None,
    }
}

// ---- docs ----

fn doc_blocks() -> Vec<String> {
    let doc =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/reference.md")).unwrap();
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in doc.lines() {
        if line.starts_with("```") {
            match cur.take() {
                Some(b) => out.push(b),
                None => cur = Some(String::new()),
            }
        } else if let Some(b) = &mut cur {
            b.push_str(line);
            b.push('\n');
        }
    }
    out
}

fn has_run(b: &str) -> bool {
    b.lines().any(|l| l.trim_start().starts_with("run "))
}

#[test]
fn doc_blocks_with_run_compile() {
    let blocks: Vec<String> = doc_blocks().into_iter().filter(|b| has_run(b)).collect();
    assert!(blocks.len() >= 2, "{}", blocks.len());
    for b in blocks {
        // a recipe may use a resource it does not declare
        let src = if b.contains("resource packer") {
            b
        } else {
            format!("resource packer 2\n{b}")
        };
        ok(&src);
    }
}

#[test]
fn doc_recipes_compile_when_wrapped() {
    let blocks: Vec<String> = doc_blocks()
        .into_iter()
        .filter(|b| !has_run(b) && !b.starts_with("waitline"))
        .collect();
    assert!(blocks.len() >= 5, "{}", blocks.len());
    for b in blocks {
        let first = b.split_whitespace().next().unwrap_or("");
        let src = if ["arrive", "resource", "process"].contains(&first) {
            format!("resource nurse 1\nresource doctor 1\nresource machine 1\n{b}run 100 reps 2\n")
        } else {
            format!(
                "resource barista 1\nresource nurse 1\nresource doctor 1\nresource machine 1\narrive x every 5 {{\n{b}\n}}\nrun 100 reps 2\n"
            )
        };
        ok(&src);
    }
}

// ---- lowering ----

#[test]
fn coffee_exact() {
    let src = "# Coffee\nunit min\nlet baristas = 1\n\nresource barista baristas\n\narrive customer every exp(2) {\n  use barista for tri(1, 1.5, 3)\n}\n\nrun 8h reps 1000\n";
    let md = ok(src);
    assert_eq!(md.unit, TimeUnit::Minutes);
    assert_eq!(md.params, vec![("baristas".to_string(), 1.0)]);
    assert_eq!(
        md.resources,
        vec![Resource {
            name: "barista".into(),
            capacity: Capacity::Fixed(1),
            lifo: false,
            line: 5
        }]
    );
    let exp = Expr::Draw {
        site: 0,
        dist: Dist::Exp {
            mean: Box::new(num(2.0)),
        },
    };
    assert_eq!(
        md.sources,
        vec![Source {
            name: "customer".into(),
            arrivals: Arrivals::Every {
                gap: exp,
                first: None
            },
            limit: None,
            until: None,
            entry: 0,
            line: 7
        }]
    );
    let tri = Expr::Draw {
        site: 1,
        dist: Dist::Tri {
            lo: Box::new(num(1.0)),
            mode: Box::new(num(1.5)),
            hi: Box::new(num(3.0)),
        },
    };
    assert_eq!(
        ops(&md),
        vec![
            seize(0, 1),
            Op::Delay(tri),
            Op::Release { res: 0, qty: 1 },
            Op::Leave { exit: 0 }
        ]
    );
    assert_eq!(
        md.code.iter().map(|i| i.line).collect::<Vec<_>>(),
        vec![8, 8, 8, 8]
    );
    assert_eq!(md.sites, vec![7, 8]);
    assert_eq!(md.exits, vec!["done".to_string()]);
    assert_eq!(
        md.run,
        RunSpec::For {
            length: 480.0,
            warmup: 0.0,
            reps: 1000,
            seed: 1
        }
    );
}

#[test]
fn units_and_durations() {
    let md = ok(
        "unit s\nlet a = 2 min\nlet b = 1.5h\nlet c = 1d\nlet dd = 90s\nlet e = 3 day\nlet f = 2 hr\nlet g = 4 sec\nresource r 1\narrive x every 1 { use r for 1 }\nrun 1h\n",
    );
    let p: Vec<f64> = md.params.iter().map(|p| p.1).collect();
    assert_eq!(p, vec![120.0, 5400.0, 86400.0, 90.0, 259200.0, 7200.0, 4.0]);
    assert_eq!(md.unit, TimeUnit::Seconds);
    assert_eq!(
        md.run,
        RunSpec::For {
            length: 3600.0,
            warmup: 0.0,
            reps: 100,
            seed: 1
        }
    );
}

#[test]
fn unit_anywhere_applies_to_whole_file() {
    let md = ok("let a = 90 min\nresource r 1\narrive x every 1 { use r for 1 }\nrun 1d\nunit h\n");
    assert_eq!(md.params[0].1, 1.5);
    assert_eq!(md.unit, TimeUnit::Hours);
    assert_eq!(
        md.run,
        RunSpec::For {
            length: 24.0,
            warmup: 0.0,
            reps: 100,
            seed: 1
        }
    );
}

#[test]
fn percent_and_remainder() {
    let md = ok(
        "let a = 30%\nlet b = 7 % 4\nlet c = 10%3\nlet dd = 10 % 3\nlet e = 50% and 1\nlet f = 5 - 10%\nresource r 1\narrive x every 1 { use r for 1 }\nrun 1\n",
    );
    let p: Vec<f64> = md.params.iter().map(|p| p.1).collect();
    assert_eq!(p, vec![0.3, 3.0, 1.0, 1.0, 1.0, 4.9]);
}

#[test]
fn precedence_and_folding() {
    let md = ok(
        "let a = 2 + 3 * 4\nlet b = -2 * 3\nlet c = 1 or 0 and 0\nlet dd = not 1 < 2\nlet e = (1 + 2) * 3\nlet f = 2 - 3 - 4\nlet g = max(1, 5, 3) + min(4, 2) + abs(-1) + floor(1.5) + ceil(1.2) + round(2.5)\nlet hh = 1e3 + 2E-1\nlet i = 3 >= 3\nresource r 1\narrive x every 1 { use r for 1 }\nrun 1\n",
    );
    let p: Vec<f64> = md.params.iter().map(|p| p.1).collect();
    assert_eq!(
        p,
        vec![
            14.0,
            -6.0,
            1.0,
            0.0,
            9.0,
            -5.0,
            5.0 + 2.0 + 1.0 + 1.0 + 2.0 + 3.0,
            1000.2,
            1.0
        ]
    );
}

#[test]
fn runtime_expression_not_folded() {
    let md = ok("resource r 2\narrive x every 1 { delay queue(r) + 2 * 3 }\nrun 1\n");
    assert_eq!(
        md.code[0].op,
        Op::Delay(Expr::Bin(
            BinOp::Add,
            Box::new(Expr::Queue(0)),
            Box::new(num(6.0))
        ))
    );
}

#[test]
fn resources_and_schedules() {
    let md = ok(
        "unit h\nresource a 3 lifo\nresource b schedule { 0: 1, 2h: 3, 150 min: 0 } repeat 1d lifo\nresource c schedule {\n  0: 2\n  5: 4,\n}\narrive x every 1 { use a for 1; use b for 1; use c for 1 }\nrun 1\n",
    );
    assert_eq!(md.resources[0].capacity, Capacity::Fixed(3));
    assert!(md.resources[0].lifo);
    assert_eq!(
        md.resources[1].capacity,
        Capacity::Schedule(Table {
            points: vec![(0.0, 1.0), (2.0, 3.0), (2.5, 0.0)],
            period: Some(24.0)
        })
    );
    assert!(md.resources[1].lifo);
    assert_eq!(
        md.resources[2].capacity,
        Capacity::Schedule(Table {
            points: vec![(0.0, 2.0), (5.0, 4.0)],
            period: None
        })
    );
    assert_eq!(md.resources[2].line, 4);
}

#[test]
fn arrive_every_first_limit_until() {
    let md =
        ok("resource r 1\narrive a every 2 first 0 limit 500 until 3h { use r for 1 }\nrun 1d\n");
    let s = &md.sources[0];
    assert_eq!(
        s.arrivals,
        Arrivals::Every {
            gap: num(2.0),
            first: Some(num(0.0))
        }
    );
    assert_eq!(s.limit, Some(500));
    assert_eq!(s.until, Some(180.0));
}

#[test]
fn arrive_rate_table() {
    let md = ok(
        "unit min\nresource b 1\narrive c rate { 0h: 20 per h, 2h: 6, 5h: 0 per d } repeat 24h { use b for 1 }\nrun 1d\n",
    );
    let s = &md.sources[0];
    let Arrivals::Rate { table, site } = &s.arrivals else {
        panic!()
    };
    assert_eq!(*site, 0);
    assert_eq!(table.period, Some(1440.0));
    assert_eq!(
        table.points,
        vec![(0.0, 20.0 * 60.0 / 3600.0), (120.0, 6.0), (300.0, 0.0)]
    );
    assert_eq!(md.sites, vec![3]);
}

#[test]
fn site_numbers_in_text_order() {
    let src = "resource r 1\narrive a rate { 0: 1 } {\n  delay exp(uniform(1, 2))\n  branch {\n    50% { delay pick(1: 1, 2: 3) }\n  }\n  delay normal(0, 1)\n}\nrun 1\n";
    let md = ok(src);
    assert_eq!(md.sites, vec![2, 3, 3, 4, 5, 7]);
    let Arrivals::Rate { site, .. } = md.sources[0].arrivals else {
        panic!()
    };
    assert_eq!(site, 0);
    let Op::Delay(Expr::Draw {
        site,
        dist: Dist::Exp { mean },
    }) = &md.code[0].op
    else {
        panic!()
    };
    assert_eq!(*site, 1);
    assert!(matches!(**mean, Expr::Draw { site: 2, .. }));
    let Op::Branch { site, .. } = &md.code[1].op else {
        panic!()
    };
    assert_eq!(*site, 3);
    let Op::Delay(Expr::Draw {
        site,
        dist: Dist::Pick { values, weights },
    }) = &md.code[2].op
    else {
        panic!()
    };
    assert_eq!(*site, 4);
    assert_eq!(values, &vec![num(1.0), num(2.0)]);
    assert_eq!(weights, &vec![0.25, 0.75]);
}

#[test]
fn all_distributions_lower() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  delay lognormal(5, 2)\n  delay erlang(3, 2)\n  delay gamma(2, 3)\n  delay weibull(1.5, 2)\n  delay uniform(1, 2)\n}\nrun 1\n",
    );
    let kinds: Vec<&Dist> = md
        .code
        .iter()
        .filter_map(|i| {
            if let Op::Delay(Expr::Draw { dist, .. }) = &i.op {
                Some(dist)
            } else {
                None
            }
        })
        .collect();
    assert!(matches!(kinds[0], Dist::Lognormal { .. }));
    assert!(matches!(kinds[1], Dist::Erlang { .. }));
    assert!(matches!(kinds[2], Dist::Gamma { .. }));
    assert!(matches!(kinds[3], Dist::Weibull { .. }));
    assert!(matches!(kinds[4], Dist::Uniform { .. }));
}

#[test]
fn seize_release_quantity_priority() {
    let md = ok(
        "let n = 2\nresource r 3\nresource ss 5\narrive a every 1 {\n  seize r n priority -1\n  seize ss (n + 1)\n  release r 2\n  release ss 3\n}\nrun 1\n",
    );
    assert_eq!(
        ops(&md),
        vec![
            Op::Seize {
                res: 0,
                qty: 2,
                priority: Expr::Num(-1.0),
                maxwait: None
            },
            seize(1, 3),
            Op::Release { res: 0, qty: 2 },
            Op::Release { res: 1, qty: 3 },
            Op::Leave { exit: 0 },
        ]
    );
}

#[test]
fn use_lowers_to_seize_delay_release() {
    let md = ok("resource r 3\narrive a every 1 { use r 2 priority 1 for 4 }\nrun 1\n");
    assert_eq!(
        ops(&md),
        vec![
            Op::Seize {
                res: 0,
                qty: 2,
                priority: num(1.0),
                maxwait: None
            },
            Op::Delay(num(4.0)),
            Op::Release { res: 0, qty: 2 },
            Op::Leave { exit: 0 }
        ]
    );
}

#[test]
fn maxwait_block_out_of_line() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  use r maxwait 5 { leave reneged } for 2\n  delay 1\n}\nrun 1\n",
    );
    assert_eq!(
        ops(&md),
        vec![
            Op::Seize {
                res: 0,
                qty: 1,
                priority: num(0.0),
                maxwait: Some(MaxWait {
                    wait: num(5.0),
                    on_timeout: 5
                })
            },
            Op::Delay(num(2.0)),
            Op::Release { res: 0, qty: 1 },
            Op::Delay(num(1.0)),
            Op::Leave { exit: 0 },
            Op::Leave { exit: 1 },
        ]
    );
    assert_eq!(md.exits, vec!["done".to_string(), "reneged".to_string()]);
}

#[test]
fn maxwait_goto_and_nested() {
    let md = ok(
        "resource r 1\nprocess p { leave lost }\narrive a every 1 { seize r maxwait 1 { seize r maxwait 2 { goto p } ; goto p } ; release r }\nrun 1\n",
    );
    // arrive body first? process p is first in source order
    assert_eq!(md.processes, vec![("p".to_string(), 0)]);
    assert_eq!(md.sources[0].entry, 1);
    let Op::Seize {
        maxwait: Some(mw), ..
    } = &md.code[1].op
    else {
        panic!()
    };
    // [0] Leave lost, [1] Seize, [2] Release, [3] Leave done, [4] inner seize, [5] goto, [6] goto, ...
    let t = mw.on_timeout as usize;
    assert!(matches!(
        md.code[t].op,
        Op::Seize {
            maxwait: Some(_),
            ..
        }
    ));
    assert_eq!(md.code[t + 1].op, Op::Jump(0));
}

#[test]
fn if_else_layout() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  if queue(r) > 2 { delay 1 } else { delay 2 }\n  delay 3\n}\nrun 1\n",
    );
    let cond = Expr::Bin(BinOp::Gt, Box::new(Expr::Queue(0)), Box::new(num(2.0)));
    assert_eq!(
        ops(&md),
        vec![
            Op::JumpIfNot { cond, target: 3 },
            Op::Delay(num(1.0)),
            Op::Jump(4),
            Op::Delay(num(2.0)),
            Op::Delay(num(3.0)),
            Op::Leave { exit: 0 },
        ]
    );
}

#[test]
fn if_without_else_and_else_if() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  if 1 { delay 1 }\n  if 0 { delay 2 } else if 1 { delay 3 } else { delay 4 }\n}\nrun 1\n",
    );
    assert_eq!(
        ops(&md),
        vec![
            Op::JumpIfNot {
                cond: num(1.0),
                target: 2
            },
            Op::Delay(num(1.0)),
            Op::JumpIfNot {
                cond: num(0.0),
                target: 5
            },
            Op::Delay(num(2.0)),
            Op::Jump(9),
            Op::JumpIfNot {
                cond: num(1.0),
                target: 8
            },
            Op::Delay(num(3.0)),
            Op::Jump(9),
            Op::Delay(num(4.0)),
            Op::Leave { exit: 0 },
        ]
    );
}

#[test]
fn if_leave_does_not_jump_over_missing_else() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  if queue(r) >= 8 { leave balked }\n  delay 1\n}\nrun 1\n",
    );
    let ops = ops(&md);
    assert!(matches!(ops[0], Op::JumpIfNot { target: 2, .. }));
    assert_eq!(ops[1], Op::Leave { exit: 1 });
    assert_eq!(ops[2], Op::Delay(num(1.0)));
}

#[test]
fn branch_layout_with_else() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  branch {\n    25% { delay 1 }\n    25% { delay 2 }\n    else { delay 3 }\n  }\n  delay 4\n}\nrun 1\n",
    );
    assert_eq!(
        ops(&md),
        vec![
            Op::Branch {
                site: 0,
                arms: vec![(0.25, 1), (0.5, 3)],
                otherwise: 5
            },
            Op::Delay(num(1.0)),
            Op::Jump(6),
            Op::Delay(num(2.0)),
            Op::Jump(6),
            Op::Delay(num(3.0)),
            Op::Delay(num(4.0)),
            Op::Leave { exit: 0 },
        ]
    );
}

#[test]
fn branch_without_else_and_cumulative() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  branch {\n    10% { delay 1 }\n    20% { leave }\n    30% { delay 3 }\n  }\n}\nrun 1\n",
    );
    let Op::Branch {
        arms, otherwise, ..
    } = &md.code[0].op
    else {
        panic!()
    };
    assert_eq!(arms.len(), 3);
    assert_eq!(
        arms.iter().map(|a| a.0).collect::<Vec<_>>(),
        vec![0.1, 0.3, 0.6]
    );
    assert_eq!(*otherwise, 5);
    assert_eq!(md.code[3].op, Op::Leave { exit: 0 });
}

#[test]
fn goto_processes_and_entries() {
    let md = ok(
        "resource dr 1\narrive p every 5 {\n  branch { 25% { goto urgent } }\n  use dr for 1\n}\nprocess urgent { use dr priority -1 for 2 }\nrun 10\n",
    );
    assert_eq!(md.processes, vec![("urgent".to_string(), 6)]);
    assert_eq!(md.code[1].op, Op::Jump(6));
}

#[test]
fn set_record_attrs_age_wip() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  set x = now\n  set y = x + age\n  record t = wip(a) + busy(r) + idle(r) + capacity(r)\n  record t = y\n}\nrun 1\n",
    );
    assert_eq!(md.attrs, vec!["x".to_string(), "y".to_string()]);
    assert_eq!(md.records, vec!["t".to_string()]);
    assert_eq!(
        md.code[0].op,
        Op::Set {
            attr: 0,
            value: Expr::Now
        }
    );
    assert_eq!(
        md.code[1].op,
        Op::Set {
            attr: 1,
            value: Expr::Bin(BinOp::Add, Box::new(Expr::Attr(0)), Box::new(Expr::Age))
        }
    );
    assert!(matches!(md.code[2].op, Op::Record { record: 0, .. }));
    assert_eq!(
        md.code[3].op,
        Op::Record {
            record: 0,
            value: Expr::Attr(1)
        }
    );
}

#[test]
fn attribute_read_before_set_in_text() {
    let md = ok("resource r 1\narrive a every 1 {\n  delay x\n  set x = 1\n}\nrun 1\n");
    assert_eq!(md.code[0].op, Op::Delay(Expr::Attr(0)));
}

#[test]
fn leave_labels() {
    let md = ok(
        "resource r 1\narrive a every 1 {\n  if 1 { leave balked }\n  if 1 { leave done }\n  if 1 { leave balked }\n  if 1 { leave other }\n}\nrun 1\n",
    );
    assert_eq!(
        md.exits,
        vec![
            "done".to_string(),
            "balked".to_string(),
            "other".to_string()
        ]
    );
}

#[test]
fn run_forms() {
    let md = ok(
        "resource r 1\narrive a every 1 limit 5 { use r for 1 }\nrun until done reps 7 seed 9\n",
    );
    assert_eq!(md.run, RunSpec::UntilDone { reps: 7, seed: 9 });
    let md = ok(
        "let w = 2\nresource r 1\narrive a every 1 { use r for 1 }\nrun 10h warmup w * 1h seed 3 reps 4\n",
    );
    assert_eq!(
        md.run,
        RunSpec::For {
            length: 600.0,
            warmup: 120.0,
            reps: 4,
            seed: 3
        }
    );
}

#[test]
fn trailing_leave_is_omitted_after_terminal() {
    let md = ok("resource r 1\narrive a every 1 { delay 1; leave }\nrun 1\n");
    assert_eq!(ops(&md), vec![Op::Delay(num(1.0)), Op::Leave { exit: 0 }]);
}

#[test]
fn newlines_inside_parens_and_semicolons() {
    let md = ok("resource r 1\narrive a every 1 { delay max(\n 1,\n 2\n ); delay 3 }\nrun 1\n");
    assert_eq!(md.code[0].op, Op::Delay(num(2.0)));
    assert_eq!(md.code[1].op, Op::Delay(num(3.0)));
}

// ---- overrides ----

const OV: &str =
    "let n = 2\nlet m = n * 3\nresource r m\narrive a every 1 { use r for n }\nrun 1\n";

#[test]
fn override_replaces_and_recomputes() {
    let (md, _) = compile(OV, &[("n".into(), 5.0)]).unwrap();
    assert_eq!(
        md.params,
        vec![("n".to_string(), 5.0), ("m".to_string(), 15.0)]
    );
    assert_eq!(md.resources[0].capacity, Capacity::Fixed(15));
    assert_eq!(md.code[1].op, Op::Delay(num(5.0)));
    let (md, _) = compile(OV, &[("m".into(), 4.0)]).unwrap();
    assert_eq!(md.params[1].1, 4.0);
}

#[test]
fn override_unknown_rejected() {
    let e = compile(OV, &[("nn".into(), 5.0)]).unwrap_err();
    assert_eq!((e[0].code, e[0].line, e[0].col), ("E015", 1, 1));
    assert_eq!(e[0].help.as_deref(), Some("did you mean `n`?"));
}

#[test]
fn override_invalid_values_still_checked() {
    let e = compile(OV, &[("m".into(), 0.0)]).unwrap_err();
    assert!(e.iter().any(|d| d.code == "E043"));
}

// ---- checks ----

#[test]
fn e001_unexpected_character() {
    err_at("resource r 1\nrun 10 @\n", "E001", 2, 8);
}

#[test]
fn e002_syntax() {
    err_at("run\n", "E002", 1, 4);
    err_at("resource r 1 2\n", "E002", 1, 14);
    err_at("hello\n", "E002", 1, 1);
    err_m("seize r 1 2", "E002", 13);
    err_at(&m("delay (1"), "E002", 4, 1);
    err_m("delay 1 < 2 < 3", "E002", 15);
    err_at(
        "resource r 1\narrive a every 5 { delay 1\nrun 10\n",
        "E002",
        2,
        18,
    );
    err_at("}\n", "E002", 1, 1);
    let d = diags(&m("delya 5"));
    assert_eq!(d[0].help.as_deref(), Some("did you mean `delay`?"));
    err_at("resource r schedule { 0: 1 2: 3 }\n", "E002", 1, 28);
    err_at("resource r schedule { 0: 1 per h }\n", "E002", 1, 28);
    err_at("run 10 warmup 1 warmup 2\n", "E002", 1, 17);
    err_at("run until done warmup 3\n", "E025", 1, 16);
    let d = diags("unit weeks\n");
    assert_eq!((d[0].code, d[0].col), ("E002", 6));
    err_m("branch { 10 { delay 1 } }", "E002", 12);
    err_m("branch { else { delay 1 } 10% { delay 2 } }", "E002", 29);
    assert_eq!(
        diags(&m("branch { else { delay 1 } 10% { delay 2 } }")).len(),
        1
    );
}

#[test]
fn e003_nesting() {
    let deep = format!("let a = {}1{}\n", "(".repeat(100), ")".repeat(100));
    err_at(&deep, "E003", 1, 73);
    // a flat chain is not nesting; only the right-hand side nests
    ok(&format!(
        "let a = 1{}\nresource r a\narrive c every 1 {{ use r for 1 }}\nrun 1\n",
        " + 1".repeat(100)
    ));
    let right = format!("let a = {}1{}\n", "1 - (".repeat(100), ")".repeat(100));
    assert!(diags(&right).iter().any(|d| d.code == "E003"));
    let neg = format!("let a = {}1\n", "-".repeat(1000));
    assert!(diags(&neg).iter().any(|d| d.code == "E003"));
    let blocks = format!(
        "resource r 1\narrive a every 1 {{ {}delay 1 {} }}\nrun 1\n",
        "if 1 { ".repeat(70),
        "}".repeat(70)
    );
    assert!(diags(&blocks).iter().any(|d| d.code == "E003"));
    let elseif = format!(
        "resource r 1\narrive a every 1 {{ if 0 {{ }} {} }}\nrun 1\n",
        "else if 0 { } ".repeat(200)
    );
    ok(&elseif); // an `else if` chain is not nesting
    // 60 nested blocks are fine
    let ok_blocks = format!(
        "resource r 1\narrive a every 1 {{ {}delay 1 {} }}\nrun 1\n",
        "if 1 { ".repeat(30),
        "}".repeat(30)
    );
    ok(&ok_blocks);
}

#[test]
fn e004_reserved_names() {
    let d = diags("let h = 3\n");
    assert_eq!((d[0].code, d[0].col), ("E004", 5));
    assert_eq!(
        d[0].message,
        "`h` is a time unit and cannot be used as a name"
    );
    err_at("let queue = 1\n", "E004", 1, 5);
    err_at("resource run 1\n", "E004", 1, 10);
    err_at("let min = 1\n", "E004", 1, 5);
    err_at("process age { }\n", "E004", 1, 9);
    err_m("set unit = 1", "E004", 7);
    err_m("seize h", "E004", 9);
    err_m("delay day", "E004", 9);
    err_m("leave until", "E004", 9);
}

#[test]
fn e010_duplicates() {
    err_at("resource r 1\nlet r = 2\n", "E010", 2, 5);
    err_at("let a = 1\nlet a = 2\n", "E010", 2, 5);
    err_at("process p { }\narrive p every 1 { }\n", "E010", 2, 8);
    err_at("let k = 1\narrive a every 1 { set k = 2 }\n", "E010", 2, 24);
}

#[test]
fn e011_unknown_name() {
    let d = diags("let alpha = 1\nlet b = alpah\n");
    let d = d.iter().find(|d| d.code == "E011").unwrap();
    assert_eq!((d.line, d.col), (2, 9));
    assert_eq!(d.help.as_deref(), Some("did you mean `alpha`?"));
    err_m("delay y", "E011", 9);
    err_m("delay r", "E011", 9);
    err_at("let a = b\nlet b = 1\n", "E011", 1, 9);
    err_at("resource r 1\nlet a = r\n", "E011", 2, 9);
}

#[test]
fn e012_unknown_resource_with_help() {
    let src = "resource barista 1\narrive customer every 2 {\n  seize baristas\n}\nrun 10\n";
    let d = diags(src);
    let d = d.iter().find(|d| d.code == "E012").unwrap();
    assert_eq!((d.line, d.col, d.len), (3, 9, 8));
    assert_eq!(d.help.as_deref(), Some("did you mean `barista`?"));
    err_m("release q", "E012", 11);
    err_m("delay queue(q)", "E012", 15);
}

#[test]
fn e013_e014_unknown_arrive_process() {
    err_m("delay wip(q)", "E013", 13);
    err_m("goto nowhere", "E014", 8);
    err_m("goto r", "E014", 8);
}

#[test]
fn e016_record_name_collision() {
    err_m("record r = 1", "E016", 10);
    err_m("record a = 1", "E016", 10);
    ok(&m("record rr = 1"));
}

#[test]
fn e020_to_e027_run_and_model() {
    err_at(
        "resource r 1\narrive a every 5 { use r for 1 }\n",
        "E020",
        1,
        1,
    );
    err_at(&format!("{}run 20\n", m("use r for 1")), "E021", 6, 1);
    err_at(
        "unit min\nunit h\nresource r 1\narrive a every 1 { use r for 1 }\nrun 1\n",
        "E022",
        2,
        6,
    );
    err_at("resource r 1\nrun 10\n", "E023", 1, 1);
    err_at(
        "resource r 1\narrive a every 5 { use r for 1 }\nrun until done\n",
        "E024",
        2,
        8,
    );
    ok("resource r 1\narrive a every 5 until 9 { use r for 1 }\nrun until done\n");
    let base = "resource r 1\narrive a every 5 { use r for 1 }\n";
    err_at(&format!("{base}run 10 warmup 10\n"), "E025", 3, 15);
    err_at(&format!("{base}run 10 warmup 20\n"), "E025", 3, 15);
    err_at(&format!("{base}run 10 warmup -1\n"), "E025", 3, 15);
    err_at(&format!("{base}run 0\n"), "E026", 3, 5);
    err_at(&format!("{base}run -5\n"), "E026", 3, 5);
    err_at(&format!("{base}run 10 reps 0\n"), "E027", 3, 13);
    err_at(&format!("{base}run 10 reps -2\n"), "E027", 3, 13);
}

#[test]
fn e028_whole_numbers() {
    err_at("resource r 1.5\n", "E028", 1, 12);
    err_m("seize r 1.5", "E028", 11);
    let base = "resource r 1\narrive a every 5 { use r for 1 }\n";
    err_at(&format!("{base}run 10 reps 2.5\n"), "E028", 3, 13);
    err_at(&format!("{base}run 10 seed 1.5\n"), "E028", 3, 13);
    err_at(
        "resource r 1\narrive a every 5 limit 2.5 { use r for 1 }\nrun 1\n",
        "E028",
        2,
        24,
    );
    err_at("resource r 1e12\n", "E028", 1, 12);
    ok("let n = 2\nresource r n + 1\narrive a every 5 limit n * 2 { use r for 1 }\nrun 1 reps n\n");
}

#[test]
fn e030_negative_capacity() {
    err_at("resource r -1\n", "E030", 1, 12);
    err_at("resource r schedule { 0: 1, 5: -2 }\n", "E030", 1, 32);
}

#[test]
fn e031_e032_e033_let_restrictions() {
    err_at("let a = age\n", "E031", 1, 9);
    err_at(
        "let b = k\nresource r 1\narrive a every 5 { set k = 1 }\nrun 1\n",
        "E031",
        1,
        9,
    );
    err_at("let a = exp(1)\n", "E032", 1, 9);
    err_at("let a = now\n", "E032", 1, 9);
    err_at("resource r 1\nlet a = queue(r)\n", "E032", 2, 9);
    err_at("let a = pick(1: 1)\n", "E032", 1, 9);
    err_at("resource r now\n", "E033", 1, 12);
    err_at(
        "resource r 1\narrive a every 5 limit queue(r) { }\nrun 1\n",
        "E033",
        2,
        24,
    );
    err_at("let a = 1e308 * 1e308\n", "E033", 1, 9);
}

#[test]
fn e034_arrive_expressions() {
    err_at(
        "resource r 1\narrive a every age { }\nrun 1\n",
        "E034",
        2,
        16,
    );
    err_at(
        "resource r 1\narrive a every k { set k = 1 }\nrun 1\n",
        "E034",
        2,
        16,
    );
    err_at(
        "resource r 1\narrive a every 1 first age { }\nrun 1\n",
        "E034",
        2,
        24,
    );
    ok("resource r 1\narrive a every now + queue(r) { }\nrun 1\n");
}

#[test]
fn e035_division_by_zero() {
    err_at("let a = 1 / 0\n", "E035", 1, 9);
    err_at("let a = 5 % (2 - 2)\n", "E035", 1, 9);
    err_m("delay 1 / 0", "E035", 9);
    err_m("delay queue(r) / 0", "E035", 9);
}

#[test]
fn e036_arity() {
    err_m("delay min()", "E036", 9);
    err_m("delay abs(1, 2)", "E036", 9);
    err_m("delay queue(r, r)", "E036", 9);
    err_m("delay exp(1, 2)", "E036", 9);
    err_m("delay tri(1, 2)", "E036", 9);
    err_m("delay uniform(1)", "E036", 9);
}

#[test]
fn e037_distribution_arguments() {
    for b in [
        "exp(0)",
        "exp(-1)",
        "uniform(3, 1)",
        "tri(1, 5, 3)",
        "tri(2, 2, 2)",
        "tri(5, 1, 3)",
        "normal(1, -1)",
        "lognormal(0, 1)",
        "lognormal(1, -1)",
        "erlang(0, 2)",
        "erlang(1, 0.5)",
        "erlang(1, 0)",
        "gamma(0, 1)",
        "gamma(1, 0)",
        "weibull(0, 1)",
        "weibull(1, -1)",
    ] {
        err_m(&format!("delay {b}"), "E037", 9);
    }
    ok(&m("delay tri(1, 2, 2)"));
    ok(&m("delay normal(1, 0)"));
    ok(&m("delay exp(queue(r))"));
    ok(&m("delay uniform(2, 2)"));
}

#[test]
fn e038_pick() {
    err_m("delay pick()", "E038", 9);
    err_m("delay pick(1: 0)", "E038", 17);
    err_m("delay pick(1: -2)", "E038", 17);
    err_m("delay pick(1: queue(r))", "E033", 17);
    err_m("delay pick(1: x)", "E011", 17);
}

#[test]
fn e039_to_e042_tables() {
    err_at("resource r schedule { 1: 2 }\n", "E039", 1, 23);
    err_at("resource r schedule { }\n", "E039", 1, 21);
    err_at("resource r schedule { 0: 1, 0: 2 }\n", "E040", 1, 29);
    err_at("resource r schedule { 0: 1, 5: 2, 3: 1 }\n", "E040", 1, 35);
    err_at(
        "resource r schedule { 0: 1, 5: 2 } repeat 5\n",
        "E041",
        1,
        43,
    );
    err_at(
        "resource r schedule { 0: 1, 5: 2 } repeat 4\n",
        "E041",
        1,
        43,
    );
    ok("resource r schedule { 0: 1, 5: 2 } repeat 5.5\narrive a every 1 { use r for 1 }\nrun 1\n");
    err_at(
        "resource r 1\narrive a rate { 0: -1 } { }\nrun 1\n",
        "E042",
        2,
        20,
    );
    err_at(
        "resource r 1\narrive a rate { 0: 0, 1: 0 per h } { }\nrun 1\n",
        "E042",
        2,
        15,
    );
    err_at(
        "resource r 1\narrive a rate { 1: 5 } { }\nrun 1\n",
        "E039",
        2,
        17,
    );
    err_at(
        "resource r 1\narrive a rate { 0: 5 } repeat 0 { }\nrun 1\n",
        "E041",
        2,
        31,
    );
}

#[test]
fn e043_zero_capacity() {
    err_at("resource r 0\n", "E043", 1, 10);
    err_at("resource r schedule { 0: 0, 5: 0 }\n", "E043", 1, 10);
    ok("resource r schedule { 0: 0, 5: 1 }\narrive a every 1 { use r for 1 }\nrun 1\n");
}

#[test]
fn e044_quantity() {
    err_m("seize r 0", "E044", 11);
    err_m("seize r 2", "E044", 11);
    err_m("release r 5", "E044", 13);
    err_m("use r 3 for 1", "E044", 9);
    ok("resource r schedule { 0: 1, 5: 4 }\narrive a every 1 { use r 4 for 1 }\nrun 1\n");
}

#[test]
fn e045_e046_branch_percentages() {
    err_m("branch { 0% { delay 1 } }", "E045", 12);
    err_m("branch { 120% { delay 1 } }", "E045", 12);
    err_m("branch { 60% { delay 1 } 50% { delay 2 } }", "E046", 28);
    ok(&m("branch { 60% { delay 1 } 40% { delay 2 } }"));
    ok(&m("branch { 100% { delay 1 } }"));
    ok(&m(
        "branch { 10% { delay 1 } 20% { delay 1 } 30% { delay 1 } 40% { delay 1 } }",
    ));
    ok(&m(
        "branch { 33.3% { delay 1 } 33.3% { delay 1 } 33.4% { delay 1 } }",
    ));
}

#[test]
fn e047_maxwait_fall_through() {
    err_m("seize r maxwait 5 { delay 1 }", "E047", 11);
    err_m("use r maxwait 5 { } for 1", "E047", 9);
    err_m("seize r maxwait 5 { if 1 { leave } }", "E047", 11);
    ok(&m("seize r maxwait 5 { if 1 { leave } else { leave x } }"));
    ok(&m(
        "seize r maxwait 5 { branch { 50% { leave } else { leave } } }",
    ));
}

#[test]
fn e048_e050_function_misuse() {
    err_m("delay queue(1)", "E048", 15);
    err_m("delay queue", "E050", 9);
    err_m("delay exp", "E050", 9);
    err_m("delay min", "E050", 9);
    err_m("delay wip(r + 1)", "E048", 13);
}

// ---- warnings ----

#[test]
fn warnings() {
    let base = "resource r 1\narrive a every 5 { use r for 1 }\nrun 10\n";
    warn_at(&format!("let q = 3\n{base}"), "W001", 1, 5);
    warn_at(&format!("resource z 1\n{base}"), "W002", 1, 10);
    warn_at(&format!("process p {{ delay 1 }}\n{base}"), "W003", 1, 9);
    ok("process p { delay 1 }\nresource r 1\narrive a every 5 { goto p }\nrun 10\n");
    assert!(diags("resource r 1\nprocess p { goto q }\nprocess q { use r for 1 }\narrive a every 5 { goto p }\nrun 10\n").is_empty());
    warn_at(
        "resource r 1\nprocess p { goto q }\nprocess q { goto p }\narrive a every 5 { use r for 1 }\nrun 10\n",
        "W003",
        2,
        9,
    );
    warn_at(&m("leave; delay 1"), "W004", 3, 10);
    warn_at(
        &m("goto p; delay 1").replace("run 100", "process p { use r for 1 }\nrun 100"),
        "W004",
        3,
        11,
    );
    warn_at(&m("seize r; delay 1"), "W005", 3, 3);
    warn_at(&m("seize r; delay 1; leave"), "W005", 3, 3);
    warn_at(&m("if 1 { seize r; leave }; release r"), "W005", 3, 10);
    let d = diags(&m("seize r; delay 1; release r"));
    assert!(d.is_empty(), "{d:?}");
    assert!(diags(&m("use r for 1")).is_empty());
}

// ---- render ----

#[test]
fn render_snapshot() {
    let src = "resource barista 1\narrive customer every 2 {\n  seize baristas\n  delay exp(0)\n}\nrun 10\n";
    let d: Vec<_> = diags(src)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let out = render(&d, src, "coffee.sim");
    let want = "\
error[E012]: unknown resource `baristas`
 --> coffee.sim:3:9
  |
3 |   seize baristas
  |         ^^^^^^^^ did you mean `barista`?

error[E037]: invalid `exp` arguments: mean must be greater than 0
 --> coffee.sim:4:9
  |
4 |   delay exp(0)
  |         ^^^^^^ 
";
    // the second diagnostic has no help: no trailing text after the carets
    let want = want.replace("^^^^^^ \n", "^^^^^^\n");
    assert_eq!(out, want);
}

#[test]
fn render_warning_and_wide_numbers() {
    let src = "let q = 3\nresource r 1\narrive a every 5 { use r for 1 }\nrun 10\n";
    let out = render(&diags(src), src, "t.sim");
    assert_eq!(
        out,
        "warning[W001]: `let q` is never used\n --> t.sim:1:5\n  |\n1 | let q = 3\n  |     ^\n"
    );
    let mut long = String::new();
    for _ in 0..12 {
        long.push('\n');
    }
    long.push_str("let h = 1\n");
    let out = render(&diags(&long), &long, "t.sim");
    assert!(out.contains("13 | let h = 1\n   |     ^"), "{out}");
    assert!(
        out.contains("\n  --> t.sim:13:5\n") || out.contains(" --> t.sim:13:5"),
        "{out}"
    );
}

// ---- robustness ----

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const WORDS: &[&str] = &[
    "unit",
    "let",
    "resource",
    "schedule",
    "repeat",
    "lifo",
    "arrive",
    "every",
    "rate",
    "per",
    "first",
    "limit",
    "until",
    "process",
    "run",
    "warmup",
    "reps",
    "seed",
    "done",
    "seize",
    "delay",
    "release",
    "use",
    "for",
    "priority",
    "maxwait",
    "set",
    "record",
    "branch",
    "else",
    "if",
    "goto",
    "leave",
    "now",
    "age",
    "and",
    "or",
    "not",
    "s",
    "sec",
    "min",
    "h",
    "hr",
    "d",
    "day",
    "queue",
    "busy",
    "idle",
    "capacity",
    "wip",
    "max",
    "abs",
    "floor",
    "ceil",
    "round",
    "exp",
    "uniform",
    "tri",
    "normal",
    "lognormal",
    "erlang",
    "gamma",
    "weibull",
    "pick",
    "{",
    "}",
    "(",
    ")",
    ",",
    ":",
    ";",
    "=",
    "==",
    "!=",
    "<",
    "<=",
    ">",
    ">=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "\n",
    "\n",
    "1",
    "0",
    "2.5",
    "30%",
    "100%",
    "1e9",
    "x",
    "r",
    "a",
    "é",
    "\t",
    "#",
    "\"",
    "!",
    "9999999999999999999999",
];

const SEEDS: &[&str] = &[
    "unit min\nlet baristas = 1\nresource barista baristas\narrive customer every exp(2) {\n  use barista for tri(1, 1.5, 3)\n}\nrun 8h reps 1000\n",
    "resource nurse 2\nresource doctor 1 lifo\narrive patient every exp(6) {\n  use nurse for tri(2, 4, 8)\n  record dd = age\n  branch {\n    25% { goto urgent }\n    else { use doctor for exp(12) }\n  }\n}\nprocess urgent { use doctor priority -1 for exp(25) }\nrun 10h warmup 1h\n",
    "resource barista schedule { 0h: 1, 2h: 3, 5h: 1 } repeat 24h\narrive customer rate { 0h: 20 per h, 2h: 70 per h, 5h: 25 per h } repeat 24h { use barista maxwait exp(5) { leave reneged } for exp(1.5) }\nrun 1d\n",
    "resource packer 2\narrive order every 0 first 0 limit 500 {\n  set k = 3\n  if queue(packer) >= 8 { leave balked } else if k > 2 { delay pick(1: 1, 2: 3) } else { delay (k + 1) % 2 }\n  seize packer 2 priority k\n  release packer 2\n}\nrun until done reps 200\n",
];

fn mutate(rng: &mut Rng, s: &str) -> String {
    let mut cs: Vec<char> = s.chars().collect();
    for _ in 0..1 + rng.below(3) {
        let n = cs.len();
        match rng.below(3) {
            0 if n > 0 => {
                cs.remove(rng.below(n));
            }
            1 => {
                let c = [
                    '{', '}', '(', ')', '%', '-', 'é', '\t', '\n', ':', ',', '0', 'x', '#', '日',
                ][rng.below(15)];
                cs.insert(rng.below(n + 1), c);
            }
            _ if n > 0 => {
                let i = rng.below(n);
                let len = 1 + rng.below(6);
                let chunk: Vec<char> = cs[i..(i + len).min(n)].to_vec();
                for (k, c) in chunk.into_iter().enumerate() {
                    cs.insert(i + k, c);
                }
            }
            _ => {}
        }
    }
    cs.into_iter().collect()
}

fn exercise(src: &str, overrides: &[(String, f64)]) {
    match compile(src, overrides) {
        Ok((_, d)) => {
            render(&d, src, "f.sim");
        }
        Err(d) => {
            assert!(d.iter().any(|d| d.severity == Severity::Error));
            for x in &d {
                assert!(x.line >= 1 && x.col >= 1 && x.len >= 1);
            }
            render(&d, src, "f.sim");
        }
    }
}

#[test]
fn fuzz_never_panics() {
    let h = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut rng = Rng(0x9E3779B97F4A7C15);
            let mut docs: Vec<String> = SEEDS.iter().map(|s| s.to_string()).collect();
            docs.extend(
                doc_blocks()
                    .into_iter()
                    .filter(|b| !b.starts_with("waitline")),
            );
            let ov = vec![
                ("baristas".to_string(), 3.0),
                ("nope".to_string(), f64::NAN),
            ];
            for i in 0..210_000usize {
                let src = match i % 3 {
                    0 => {
                        let n = rng.below(80);
                        let bytes: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
                        String::from_utf8_lossy(&bytes).into_owned()
                    }
                    1 => {
                        let n = 1 + rng.below(60);
                        let mut s = String::new();
                        for _ in 0..n {
                            s.push_str(WORDS[rng.below(WORDS.len())]);
                            s.push(' ');
                        }
                        s
                    }
                    _ => {
                        let base = &docs[rng.below(docs.len())];
                        mutate(&mut rng, base)
                    }
                };
                exercise(&src, if i % 7 == 0 { &ov } else { &[] });
            }
        })
        .unwrap();
    h.join().unwrap();
}

#[test]
fn seeds_compile_cleanly() {
    for s in SEEDS {
        ok(s);
    }
}

#[test]
fn reports_all_problems_in_one_pass() {
    let src = "resource r 1\narrive a every 5 {\n  seize rr\n  delay exp(0)\n  delay zz\n  goto nope\n}\nrun 0\n";
    let e = compile(src, &[]).unwrap_err();
    let codes: Vec<&str> = e
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, vec!["E012", "E037", "E011", "E014", "E026"]);
    // syntax errors in several statements are all reported too
    let e = compile("let = 1\nresource\nrun\n", &[]).unwrap_err();
    assert_eq!(e.len(), 3);
}

// ---- unclosed blocks ----

fn only_error(src: &str) -> Diagnostic {
    let e = compile(src, &[]).unwrap_err();
    let errs: Vec<_> = e
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert_eq!(errs.len(), 1, "{errs:#?}");
    errs.into_iter().next().unwrap()
}

#[test]
fn unclosed_arrive_before_run() {
    let d = only_error("resource r 1\narrive a every 5 {\n  use r for 1\nrun 100\n");
    assert_eq!((d.line, d.col), (2, 18));
    assert_eq!(d.message, "this `{` is never closed");
    assert_eq!(d.help.as_deref(), Some("add `}` before line 4"));
}

#[test]
fn unclosed_branch_arm() {
    let src = "resource r 1\narrive a every 5 {\n  branch {\n    50% { delay 1 }\n    else { delay 2\nrun 100\n";
    let d = only_error(src);
    assert_eq!((d.line, d.col), (5, 10));
    assert_eq!(d.help.as_deref(), Some("add `}` before line 6"));
}

#[test]
fn unclosed_branch_itself() {
    let d = only_error(
        "resource r 1\narrive a every 5 {\n  branch {\n    50% { delay 1 }\n}\nrun 100\n",
    );
    assert_eq!((d.line, d.col), (2, 18));
}

#[test]
fn unclosed_at_end_of_file() {
    let d = only_error("resource r 1\nrun 100\narrive a every 5 {\n  use r for 1\n");
    assert_eq!((d.line, d.col), (3, 18));
    assert!(d.help.unwrap().starts_with("add `}` before line "));
}

#[test]
fn parsing_resumes_after_unclosed_block() {
    // the later `run` is still parsed: its own error is reported as well
    let e = compile("arrive a every 5 {\n  delay 1\nrun\n", &[]).unwrap_err();
    assert!(e.iter().any(|d| d.message.contains("never closed")));
    assert!(e.len() >= 2, "{e:#?}");
}

#[test]
fn reference_stays_small() {
    let doc =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/reference.md")).unwrap();
    assert!(doc.chars().count() < 9_500, "{}", doc.chars().count());
    assert!(doc.contains("## Reading the output"));
}
