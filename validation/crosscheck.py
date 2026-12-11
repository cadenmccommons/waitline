#!/usr/bin/env python3
"""Cross-check waitline against the SimPy twins.  See validation/simpy.md.

  validation/.venv/bin/python validation/crosscheck.py [model ...] [--reps N] [--quick]
"""
import importlib.util
import json
import math
import subprocess
import sys
from pathlib import Path

import numpy as np
from scipy import stats

ROOT = Path(__file__).resolve().parent.parent
WL = ROOT / "target/release/waitline"
sys.path.insert(0, str(ROOT / "validation/simpy"))

MODELS = {  # name: (reps, waitline file, deterministic waitline file); reps 0 = deterministic check only
    "tiny": (0, None, "validation/det/tiny_schedule.sim"),
    "clinic": (1000, "examples/clinic.sim", "validation/det/clinic_det.sim"),
    "callcenter": (1000, "examples/callcenter.sim", "validation/det/callcenter_det.sim"),
    "jobshop": (1000, "examples/jobshop.sim", "validation/det/jobshop_det.sim"),
    "warehouse": (1000, "examples/warehouse.sim", "validation/det/warehouse_det.sim"),
}
# Observation statistics min/max/sd/p50/p99 are left out of the statistical
# comparison (noisy, nothing the mean and p90 do not show). The deterministic
# comparison covers every metric waitline reports.
SKIP = (".min", ".max", ".sd", ".p50", ".p99")


def load(name):
    spec = importlib.util.spec_from_file_location("twin_" + name, ROOT / f"validation/simpy/{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def waitline(path, reps, seed):
    cmd = [str(WL), "run", str(ROOT / path), "--json", "--per-rep", "--reps", str(reps), "--seed", str(seed)]
    d = json.loads(subprocess.run(cmd, capture_output=True, text=True, check=True).stdout)
    return {k: v["per_rep"] for k, v in d["metrics"].items() if "per_rep" in v}


def simpy_reps(mod, reps, seed):
    rows = [mod.replicate(s, False) for s in np.random.SeedSequence(seed).spawn(reps)]
    keys = {k: [] for r in rows for k in r}
    for k in keys:  # replications with no observations are left out, as in waitline
        keys[k] = [r[k] for r in rows if k in r and not math.isnan(r[k])]
    return keys


def ci(xs):
    xs = np.asarray(xs, float)
    n = len(xs)
    if n < 2:
        return (xs.mean() if n else float("nan")), float("nan")
    return xs.mean(), stats.t.ppf(0.975, n - 1) * xs.std(ddof=1) / math.sqrt(n)


def statistical(name, reps, path=None):
    mod = load(name)
    wl = waitline(path or MODELS[name][1], reps, seed=20260101)
    sp = simpy_reps(mod, reps, seed=777)
    rows, bad = [], []
    for k, wv in wl.items():
        if k.endswith(SKIP):
            continue
        if k not in sp:
            bad.append(f"{k}: waitline reports it, SimPy twin does not")
            continue
        a, b = np.asarray(wv, float), np.asarray(sp[k], float)
        a = a[~np.isnan(a)]
        (ma, ha), (mb, hb) = ci(a), ci(b)
        v = a.var(ddof=1) / len(a) + b.var(ddof=1) / len(b)
        t = (0.0 if ma == mb else math.inf) if v == 0 else (ma - mb) / math.sqrt(v)
        rows.append((k, ma, ha, mb, hb, t))
    bad += [f"{k}: SimPy twin reports it, waitline does not" for k in sp if not k.endswith(SKIP) and k not in wl]
    return rows, bad


def deterministic(name):
    mod = load(name)
    wl = waitline(MODELS[name][2], 1, seed=1)
    sp = mod.replicate(np.random.SeedSequence(1), True)
    worst, diffs = 0.0, []
    for k, v in wl.items():
        a = v[0]
        if k not in sp:
            diffs.append((k, a, None))
            continue
        b = sp[k]
        if math.isnan(a) and math.isnan(b):
            continue
        err = abs(a - b) / max(1.0, abs(a))
        worst = max(worst, err)
        if not err <= 1e-9:
            diffs.append((k, a, b))
    diffs += [(k, None, sp[k]) for k in sp if k not in wl]
    return worst, diffs, len(wl)


def main():
    args = sys.argv[1:]
    quick = "--quick" in args
    reps_o = int(args[args.index("--reps") + 1]) if "--reps" in args else None
    names = [a for a in args if a in MODELS] or list(MODELS)
    results, ok = [], True
    for name in names:
        reps = reps_o or (60 if quick else MODELS[name][0])
        print(f"== {name}", flush=True)
        worst, diffs, n = deterministic(name)
        print(f"deterministic: {n} metrics, worst relative difference {worst:.2e}, {len(diffs)} over 1e-9")
        for d in diffs[:40]:
            print("   DET DIFF", d)
        if MODELS[name][0] == 0:
            ok &= not diffs
            results.append(dict(model=name, reps=0, det_worst=worst, det_diffs=[list(d) for d in diffs],
                                det_metrics=n, rows=[], missing=[], max_t=0))
            continue
        rows, bad = statistical(name, reps)
        tmax = max((abs(r[5]) for r in rows), default=0)
        print(f"statistical: {len(rows)} metrics, {reps} reps, max |t| {tmax:.2f}")
        for b in bad:
            print("   MISSING", b)
        for r in sorted(rows, key=lambda r: -abs(r[5]))[:4]:
            print(f"   top {r[0]} t={r[5]:.2f}")
        ok &= not diffs and not bad and tmax < 3.5
        results.append(dict(model=name, reps=reps, det_worst=worst, det_diffs=[list(d) for d in diffs],
                            det_metrics=n, rows=[list(r) for r in rows], missing=bad, max_t=tmax))
    if "jobshop" in names:  # the finding: same model without `set reworks = 0` (see simpy.md)
        rows, _ = statistical("jobshop", reps_o or (60 if quick else 300), "validation/findings/jobshop_no_init.sim")
        bad = sorted(rows, key=lambda r: -abs(r[5]))[:5]
        print("FINDING 1 (expected to disagree), jobshop without explicit init: max |t| %.1f" % abs(bad[0][5]))
        for r in bad:
            print(f"   {r[0]}: waitline {r[1]:.4g}, SimPy {r[3]:.4g}, t={r[5]:.1f}")
        results.append(dict(model="jobshop_no_init", rows=[list(r) for r in rows], max_t=abs(bad[0][5])))
    (ROOT / "validation/crosscheck_results.json").write_text(json.dumps(results, indent=1))
    print("ALL AGREE" if ok else "DISAGREEMENT")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
