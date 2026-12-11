use waitline::{engine, lang};

#[test]
fn coffee_shop_runs_end_to_end() {
    let src = include_str!("../examples/coffee.sim");
    let (model, warnings) = lang::compile(src, &[])
        .unwrap_or_else(|d| panic!("{}", lang::render(&d, src, "coffee.sim")));
    assert!(warnings.is_empty());
    let r = engine::run(
        &model,
        &engine::RunOptions {
            reps: None,
            seed: None,
            threads: None,
        },
    )
    .unwrap_or_else(|e| panic!("{}", e.message));
    for m in &r.metrics {
        println!(
            "{:40} {:>10.4} ±{:<8.4} [{:.3}, {:.3}]",
            m.name,
            m.mean,
            m.half_width.unwrap_or(f64::NAN),
            m.min,
            m.max
        );
    }
    for w in &r.warnings {
        println!("warning {}: {}", w.kind, w.message);
    }
    let util = r
        .metrics
        .iter()
        .find(|m| m.name == "barista.utilization")
        .unwrap();
    // Offered load is 1.8333 / 2 = 0.917; an 8 h day that starts empty sits a little below it.
    assert!(
        util.mean > 0.87 && util.mean < 0.92,
        "utilization {}",
        util.mean
    );
}
