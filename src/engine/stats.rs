//! Student-t quantile, observation summaries, percentiles.

fn betacf(a: f64, b: f64, x: f64) -> f64 {
    const FPMIN: f64 = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=100_000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-15 {
            break;
        }
    }
    h
}

/// Regularized incomplete beta function I_x(a, b).
fn betai(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt = libm::exp(
        libm::lgamma(a + b) - libm::lgamma(a) - libm::lgamma(b)
            + a * libm::log(x)
            + b * libm::log(1.0 - x),
    );
    if x < (a + 1.0) / (a + b + 2.0) {
        bt * betacf(a, b, x) / a
    } else {
        1.0 - bt * betacf(b, a, 1.0 - x) / b
    }
}

/// Two-sided 95% Student-t quantile (the 0.975 point) for `df` degrees of freedom.
pub fn t975(df: u32) -> f64 {
    let v = df.max(1) as f64;
    if df >= 200 {
        // Cornish-Fisher expansion around the normal quantile; error far below 1e-9 here.
        let z: f64 = 1.959_963_984_540_054;
        let z2 = z * z;
        let g1 = z * (z2 + 1.0) / 4.0;
        let g2 = z * (5.0 * z2 * z2 + 16.0 * z2 + 3.0) / 96.0;
        let g3 = z * (3.0 * z2 * z2 * z2 + 19.0 * z2 * z2 + 17.0 * z2 - 15.0) / 384.0;
        let g4 = z
            * (79.0 * z2 * z2 * z2 * z2 + 776.0 * z2 * z2 * z2 + 1482.0 * z2 * z2
                - 1920.0 * z2
                - 945.0)
            / 92160.0;
        return z + g1 / v + g2 / (v * v) + g3 / (v * v * v) + g4 / (v * v * v * v);
    }
    // Solve P(|T| > t) = I_{v/(v+t^2)}(v/2, 1/2) = 0.05 by bisection.
    let (mut lo, mut hi) = (0.0f64, 1000.0f64);
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let p = betai(v / 2.0, 0.5, v / (v + mid * mid));
        if p > 0.05 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// NumPy-default (linear interpolation) percentile of sorted data, `q` in [0, 1].
pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let h = (n - 1) as f64 * q;
    let lo = libm::floor(h) as usize;
    let frac = h - lo as f64;
    if lo + 1 >= n {
        return sorted[n - 1];
    }
    sorted[lo] + frac * (sorted[lo + 1] - sorted[lo])
}

/// count, mean, sd, min, max, p50, p90, p99. Sorts `obs` in place.
pub fn summarize(obs: &mut [f64]) -> [f64; 8] {
    let n = obs.len();
    if n == 0 {
        return [
            0.0,
            f64::NAN,
            f64::NAN,
            f64::NAN,
            f64::NAN,
            f64::NAN,
            f64::NAN,
            f64::NAN,
        ];
    }
    let mut sum = 0.0;
    for x in obs.iter() {
        sum += x;
    }
    let mean = sum / n as f64;
    let sd = if n < 2 {
        f64::NAN
    } else {
        let mut ss = 0.0;
        for x in obs.iter() {
            ss += (x - mean) * (x - mean);
        }
        libm::sqrt(ss / (n - 1) as f64)
    };
    obs.sort_unstable_by(f64::total_cmp);
    [
        n as f64,
        mean,
        sd,
        obs[0],
        obs[n - 1],
        percentile_sorted(obs, 0.5),
        percentile_sorted(obs, 0.9),
        percentile_sorted(obs, 0.99),
    ]
}

/// Mean and 95% half-width of the non-NaN values.
pub fn mean_hw(values: &[f64]) -> (u32, f64, Option<f64>) {
    let v: Vec<f64> = values.iter().copied().filter(|x| !x.is_nan()).collect();
    let n = v.len();
    if n == 0 {
        return (0, f64::NAN, None);
    }
    // Identical values: report them exactly, with no rounding noise in the mean or interval.
    if n >= 2 && v.iter().all(|x| *x == v[0]) {
        return (n as u32, v[0], Some(0.0));
    }
    let mean = v.iter().sum::<f64>() / n as f64;
    if n < 2 {
        return (n as u32, mean, None);
    }
    let ss: f64 = v.iter().map(|x| (x - mean) * (x - mean)).sum();
    let sd = libm::sqrt(ss / (n - 1) as f64);
    (
        n as u32,
        mean,
        Some(t975(n as u32 - 1) * sd / libm::sqrt(n as f64)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_values_have_zero_half_width() {
        let (n, mean, hw) = mean_hw(&[0.4; 100]);
        assert_eq!((n, mean, hw), (100, 0.4, Some(0.0)));
    }

    #[test]
    fn t_quantiles() {
        for (df, want) in [
            (1, 12.7062),
            (2, 4.3027),
            (3, 3.1824),
            (5, 2.5706),
            (10, 2.2281),
            (30, 2.0423),
            (99, 1.9842),
            (199, 1.9720),
            (200, 1.9719),
            (1000, 1.9623),
        ] {
            let t = t975(df);
            assert!((t - want).abs() < 5e-5, "df {df}: {t} vs {want}");
        }
        // continuity across the switch between exact and expansion
        assert!((t975(199) - t975(200)).abs() < 2e-3);
    }

    #[test]
    fn percentile_rule() {
        let d = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(percentile_sorted(&d, 0.5), 2.5);
        assert!((percentile_sorted(&d, 0.9) - 3.7).abs() < 1e-12);
        assert!((percentile_sorted(&d, 0.99) - 3.97).abs() < 1e-12);
        assert_eq!(percentile_sorted(&[5.0], 0.99), 5.0);
        let mut e: Vec<f64> = (1..=11).map(|x| x as f64).collect();
        e.reverse();
        let s = summarize(&mut e);
        assert_eq!(s[0], 11.0);
        assert_eq!(s[1], 6.0);
        assert!((s[2] - 11f64.sqrt()).abs() < 1e-12);
        assert_eq!((s[3], s[4], s[5], s[6]), (1.0, 11.0, 6.0, 10.0));
        assert!((s[7] - 10.9).abs() < 1e-12);
    }

    #[test]
    fn empty_and_single() {
        let s = summarize(&mut []);
        assert_eq!(s[0], 0.0);
        assert!(s[1].is_nan());
        let s = summarize(&mut [3.0]);
        assert_eq!(s[1], 3.0);
        assert!(s[2].is_nan());
    }
}
