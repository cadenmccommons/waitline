//! Reruns the queueing-theory cases and prints a Markdown table.
//! `cargo run --release --example theory_table > validation/theory.md` (then re-add the intro).
#[path = "../tests/theory_cases/mod.rs"]
mod theory_cases;

fn main() {
    println!("| case | metric | theory | simulated | 95% half-width | deviation (se) | pass |");
    println!("|---|---|---:|---:|---:|---:|:-:|");
    let (mut n, mut ok) = (0, 0);
    for case in theory_cases::all_cases() {
        let t0 = std::time::Instant::now();
        let rows = case();
        eprintln!("{:.1}s {}", t0.elapsed().as_secs_f64(), rows[0].case);
        for r in rows {
            n += 1;
            ok += r.pass as u32;
            println!(
                "| {} | {} | {:.5} | {:.5} | {:.5} | {:+.2} | {} |",
                r.case,
                r.metric,
                r.theory,
                r.sim,
                r.hw,
                r.dev_se,
                if r.pass { "yes" } else { "NO" }
            );
        }
    }
    println!("\n{ok} of {n} comparisons pass.");
}
