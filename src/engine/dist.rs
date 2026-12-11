//! Random variate generation. Every function validates its arguments and returns
//! an error message on violation; any NaN argument or result is an error.

use super::rng::Xoshiro;

type R = Result<f64, String>;

fn nan_check(name: &str, args: &[f64]) -> Result<(), String> {
    if args.iter().any(|a| a.is_nan()) {
        return Err(format!("{name}: argument is not a number"));
    }
    Ok(())
}

fn out(name: &str, v: f64) -> R {
    if v.is_nan() {
        Err(format!("{name}: result is not a number"))
    } else {
        Ok(v)
    }
}

/// -ln(1 - u), u in [0,1): an Exp(1) variate.
#[inline]
fn exp1(rng: &mut Xoshiro) -> f64 {
    -libm::log(1.0 - rng.uniform())
}

/// One standard normal by Box-Muller (two uniforms, one value, no caching).
#[inline]
pub fn std_normal(rng: &mut Xoshiro) -> f64 {
    let u1 = 1.0 - rng.uniform();
    let u2 = rng.uniform();
    libm::sqrt(-2.0 * libm::log(u1)) * libm::cos(2.0 * core::f64::consts::PI * u2)
}

pub fn exp(rng: &mut Xoshiro, mean: f64) -> R {
    nan_check("exp", &[mean])?;
    if mean <= 0.0 {
        return Err(format!("exp: mean must be positive (got {mean})"));
    }
    out("exp", mean * exp1(rng))
}

pub fn uniform(rng: &mut Xoshiro, lo: f64, hi: f64) -> R {
    nan_check("uniform", &[lo, hi])?;
    if lo > hi {
        return Err(format!("uniform: lo must not exceed hi (got {lo}, {hi})"));
    }
    let u = rng.uniform();
    out("uniform", lo + (hi - lo) * u)
}

pub fn tri(rng: &mut Xoshiro, lo: f64, mode: f64, hi: f64) -> R {
    nan_check("tri", &[lo, mode, hi])?;
    if !(lo <= mode && mode <= hi && lo < hi) {
        return Err(format!(
            "tri: need lo <= mode <= hi and lo < hi (got {lo}, {mode}, {hi})"
        ));
    }
    let u = rng.uniform();
    let fc = (mode - lo) / (hi - lo);
    let v = if u < fc {
        lo + libm::sqrt(u * (hi - lo) * (mode - lo))
    } else {
        hi - libm::sqrt((1.0 - u) * (hi - lo) * (hi - mode))
    };
    out("tri", v)
}

pub fn normal(rng: &mut Xoshiro, mean: f64, sd: f64) -> R {
    nan_check("normal", &[mean, sd])?;
    if sd < 0.0 {
        return Err(format!("normal: sd must not be negative (got {sd})"));
    }
    let z = std_normal(rng); // always drawn, so the stream position never depends on sd
    if sd == 0.0 {
        return Ok(mean);
    }
    out("normal", mean + sd * z)
}

pub fn lognormal(rng: &mut Xoshiro, mean: f64, sd: f64) -> R {
    nan_check("lognormal", &[mean, sd])?;
    if mean <= 0.0 {
        return Err(format!("lognormal: mean must be positive (got {mean})"));
    }
    if sd < 0.0 {
        return Err(format!("lognormal: sd must not be negative (got {sd})"));
    }
    let z = std_normal(rng);
    if sd == 0.0 {
        return Ok(mean);
    }
    let sigma2 = libm::log(1.0 + sd * sd / (mean * mean));
    let mu = libm::log(mean) - sigma2 / 2.0;
    out("lognormal", libm::exp(mu + libm::sqrt(sigma2) * z))
}

/// Marsaglia-Tsang gamma(shape, 1).
fn gamma1(rng: &mut Xoshiro, shape: f64) -> f64 {
    if shape < 1.0 {
        let g = gamma1(rng, shape + 1.0);
        let u = 1.0 - rng.uniform();
        return g * libm::pow(u, 1.0 / shape);
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / libm::sqrt(9.0 * d);
    loop {
        let x = std_normal(rng);
        let t = 1.0 + c * x;
        if t <= 0.0 {
            continue;
        }
        let v = t * t * t;
        let u = 1.0 - rng.uniform();
        if libm::log(u) < 0.5 * x * x + d - d * v + d * libm::log(v) {
            return d * v;
        }
    }
}

pub fn gamma(rng: &mut Xoshiro, shape: f64, scale: f64) -> R {
    nan_check("gamma", &[shape, scale])?;
    if shape <= 0.0 || scale <= 0.0 {
        return Err(format!(
            "gamma: shape and scale must be positive (got {shape}, {scale})"
        ));
    }
    if shape.is_infinite() {
        return Err("gamma: shape must be finite".to_string());
    }
    out("gamma", scale * gamma1(rng, shape))
}

pub fn erlang(rng: &mut Xoshiro, mean: f64, k: f64) -> R {
    nan_check("erlang", &[mean, k])?;
    if mean <= 0.0 {
        return Err(format!("erlang: mean must be positive (got {mean})"));
    }
    if k < 1.0 || k != libm::floor(k) || k.is_infinite() {
        return Err(format!("erlang: k must be a whole number >= 1 (got {k})"));
    }
    out("erlang", mean / k * gamma1(rng, k))
}

pub fn weibull(rng: &mut Xoshiro, shape: f64, scale: f64) -> R {
    nan_check("weibull", &[shape, scale])?;
    if shape <= 0.0 || scale <= 0.0 {
        return Err(format!(
            "weibull: shape and scale must be positive (got {shape}, {scale})"
        ));
    }
    out("weibull", scale * libm::pow(exp1(rng), 1.0 / shape))
}

/// Index chosen by one uniform against cumulative weights.
pub fn pick_index(rng: &mut Xoshiro, weights: &[f64]) -> usize {
    let u = rng.uniform();
    let mut cum = 0.0;
    for (i, w) in weights.iter().enumerate() {
        cum += w;
        if u < cum {
            return i;
        }
    }
    weights.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 1_000_000;

    /// Sample mean/variance within ~4 standard errors of theory.
    fn check(name: &str, mut f: impl FnMut(&mut Xoshiro) -> f64, mean: f64, var: f64, kurt: f64) {
        let mut rng = Xoshiro::for_site(42, 0, 0);
        let (mut s, mut s2) = (0.0, 0.0);
        let mut xs = Vec::with_capacity(N);
        for _ in 0..N {
            let x = f(&mut rng);
            s += x;
            xs.push(x);
        }
        let m = s / N as f64;
        for x in &xs {
            s2 += (x - m) * (x - m);
        }
        let v = s2 / (N as f64 - 1.0);
        let se_m = (var / N as f64).sqrt();
        // variance of the sample variance: (kurt - 1) var^2 / n
        let se_v = ((kurt - 1.0) * var * var / N as f64).sqrt();
        assert!((m - mean).abs() < 4.0 * se_m, "{name}: mean {m} vs {mean}");
        assert!((v - var).abs() < 4.0 * se_v, "{name}: var {v} vs {var}");
    }

    #[test]
    fn exp_moments() {
        check("exp", |r| exp(r, 3.0).unwrap(), 3.0, 9.0, 9.0);
    }

    #[test]
    fn uniform_moments() {
        check("uniform", |r| uniform(r, 2.0, 8.0).unwrap(), 5.0, 3.0, 1.8);
    }

    #[test]
    fn tri_moments() {
        let (a, c, b) = (1.0f64, 2.0f64, 6.0f64);
        let mean = (a + b + c) / 3.0;
        let var = (a * a + b * b + c * c - a * b - a * c - b * c) / 18.0;
        // kurtosis of a triangular distribution is 12/5
        check("tri", |r| tri(r, a, c, b).unwrap(), mean, var, 2.4);
    }

    #[test]
    fn normal_moments() {
        check("normal", |r| normal(r, 5.0, 2.0).unwrap(), 5.0, 4.0, 3.0);
    }

    #[test]
    fn lognormal_moments() {
        // skewed; use a mild sd so the kurtosis estimate is sane
        let (m, sd) = (4.0f64, 1.0f64);
        let s2 = (1.0 + sd * sd / (m * m)).ln();
        let kurt = (4.0 * s2).exp() + 2.0 * (3.0 * s2).exp() + 3.0 * (2.0 * s2).exp() - 3.0;
        check(
            "lognormal",
            |r| lognormal(r, m, sd).unwrap(),
            m,
            sd * sd,
            kurt,
        );
    }

    #[test]
    fn gamma_moments() {
        // shape 2.5 scale 2: mean 5, var 10, kurtosis 3 + 6/shape
        check(
            "gamma",
            |r| gamma(r, 2.5, 2.0).unwrap(),
            5.0,
            10.0,
            3.0 + 6.0 / 2.5,
        );
        // shape < 1: mean 0.4*3, var 0.4*9, kurtosis 3 + 6/0.4
        check(
            "gamma<1",
            |r| gamma(r, 0.4, 3.0).unwrap(),
            1.2,
            3.6,
            3.0 + 6.0 / 0.4,
        );
    }

    #[test]
    fn erlang_moments() {
        // mean 6, k 3: var mean^2/k = 12, kurtosis 3 + 6/k
        check("erlang", |r| erlang(r, 6.0, 3.0).unwrap(), 6.0, 12.0, 5.0);
    }

    #[test]
    fn weibull_moments() {
        let (k, l) = (2.0f64, 3.0f64);
        let g = |x: f64| libm::tgamma(x);
        let mean = l * g(1.0 + 1.0 / k);
        let var = l * l * (g(1.0 + 2.0 / k) - g(1.0 + 1.0 / k).powi(2));
        // fourth central moment via raw moments
        let m1 = mean;
        let r2 = l * l * g(1.0 + 2.0 / k);
        let r3 = l.powi(3) * g(1.0 + 3.0 / k);
        let r4 = l.powi(4) * g(1.0 + 4.0 / k);
        let c4 = r4 - 4.0 * m1 * r3 + 6.0 * m1 * m1 * r2 - 3.0 * m1.powi(4);
        check(
            "weibull",
            |r| weibull(r, k, l).unwrap(),
            mean,
            var,
            c4 / (var * var),
        );
    }

    #[test]
    fn pick_frequencies() {
        let w = [0.2, 0.5, 0.3];
        let mut rng = Xoshiro::for_site(7, 0, 0);
        let mut c = [0usize; 3];
        for _ in 0..N {
            c[pick_index(&mut rng, &w)] += 1;
        }
        for i in 0..3 {
            let p = c[i] as f64 / N as f64;
            let se = (w[i] * (1.0 - w[i]) / N as f64).sqrt();
            assert!((p - w[i]).abs() < 4.0 * se, "pick {i}: {p}");
        }
    }

    #[test]
    fn invalid_arguments() {
        let mut r = Xoshiro::for_site(1, 0, 0);
        assert!(exp(&mut r, 0.0).is_err());
        assert!(exp(&mut r, -1.0).is_err());
        assert!(exp(&mut r, f64::NAN).is_err());
        assert!(uniform(&mut r, 2.0, 1.0).is_err());
        assert!(tri(&mut r, 1.0, 0.0, 2.0).is_err());
        assert!(tri(&mut r, 1.0, 1.0, 1.0).is_err());
        assert!(normal(&mut r, 0.0, -1.0).is_err());
        assert!(lognormal(&mut r, 0.0, 1.0).is_err());
        assert!(erlang(&mut r, 1.0, 2.5).is_err());
        assert!(erlang(&mut r, 1.0, 0.0).is_err());
        assert!(gamma(&mut r, 0.0, 1.0).is_err());
        assert!(weibull(&mut r, 1.0, -1.0).is_err());
        assert_eq!(normal(&mut r, 3.0, 0.0).unwrap(), 3.0);
        assert_eq!(lognormal(&mut r, 3.0, 0.0).unwrap(), 3.0);
    }
}
