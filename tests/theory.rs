#[path = "theory_cases/mod.rs"]
mod theory_cases;
use theory_cases::*;

fn check(rows: Vec<Row>) {
    let f = failures(&rows);
    assert!(f.is_empty(), "\n{f}");
}

#[test]
fn mm1_rho_050() {
    check(mm1(0.5));
}

#[test]
fn mm1_rho_080() {
    check(mm1(0.8));
}

#[test]
fn mm1_rho_095() {
    check(mm1(0.95));
}

#[test]
fn mm1_distributions() {
    check(mm1_dist());
}

#[test]
fn mmc_2() {
    check(mmc(2));
}

#[test]
fn mmc_5() {
    check(mmc(5));
}

#[test]
fn mg1_constant() {
    check(mg1(&mg1_dists()[0]));
}

#[test]
fn mg1_erlang() {
    check(mg1(&mg1_dists()[1]));
}

#[test]
fn mg1_uniform() {
    check(mg1(&mg1_dists()[2]));
}

#[test]
fn mg1_tri() {
    check(mg1(&mg1_dists()[3]));
}

#[test]
fn mg1_lognormal() {
    check(mg1(&mg1_dists()[4]));
}

#[test]
fn mg1_gamma_half() {
    check(mg1(&mg1_dists()[5]));
}

#[test]
fn mg1_gamma_3() {
    check(mg1(&mg1_dists()[6]));
}

#[test]
fn mg1_weibull_15() {
    check(mg1(&mg1_dists()[7]));
}

#[test]
fn mg1_weibull_07() {
    check(mg1(&mg1_dists()[8]));
}

#[test]
fn mm1k_balking() {
    check(mm1k());
}

#[test]
fn erlang_b_loss() {
    check(erlang_b());
}

#[test]
fn reneging_patience() {
    check(reneging());
}

#[test]
fn priority_cobham() {
    check(priority());
}

#[test]
fn jackson_network() {
    check(jackson());
}

#[test]
fn mm_infinity() {
    check(mminf());
}

#[test]
fn nonhomogeneous_arrivals() {
    check(nhpp());
}

#[test]
fn lifo_vs_fifo() {
    check(lifo());
}

#[test]
fn capacity_schedule_exact() {
    check(schedule());
}

#[test]
fn run_until_done() {
    check(until_done());
}

#[test]
fn ci_coverage() {
    check(coverage());
}
