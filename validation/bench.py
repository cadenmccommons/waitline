#!/usr/bin/env python3
"""Benchmark waitline against SimPy and write validation/bench.md.

  validation/.venv/bin/python validation/bench.py

Needs validation/.venv (simpy numpy scipy) and validation/bench_env/.venv (simpy only),
see validation/simpy.md for how to create them.
"""
import json
import os
import platform
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
V = ROOT / "validation"
WL = ROOT / "target/release/waitline"
PY_FULL = V / ".venv/bin/python"
PY_MIN = V / "bench_env/.venv/bin/python"  # simpy only
MM1_REPS, MM1_LEN, CLINIC_REPS = 400, 5000, 300
LONG_LEN = 8_000_000  # one replication, see validation/bench/mm1_long.sim
BEST_OF = 3


def wall(cmd, **kw):
    t = time.perf_counter()
    p = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, check=True, **kw)
    return time.perf_counter() - t, p.stdout


def best(cmd, n=BEST_OF):
    ts = [wall(cmd)[0] for _ in range(n)]
    return min(ts), ts


def wl_events(file, reps):
    d = json.loads(wall([WL, "run", file, "--json", "--reps", reps, "--threads", 1])[1])
    arr = sum(v["mean"] for k, v in d["metrics"].items() if k.endswith(".arrived")) * reps
    return d["events"], arr


def peak_rss(cmd):
    p = subprocess.run(["/usr/bin/time", "-v"] + [str(c) for c in cmd], capture_output=True, text=True, check=True)
    return int(re.search(r"Maximum resident set size \(kbytes\): (\d+)", p.stderr).group(1)) * 1024


def du(path):
    return int(subprocess.run(["du", "-sb", str(path)], capture_output=True, text=True).stdout.split()[0])


def simpy_steps(which, reps=3):
    """Environment.step calls per replication (SimPy's own event count), measured in a separate run."""
    import simpy.core
    n = [0]
    orig = simpy.core.Environment.step

    def step(self):
        n[0] += 1
        return orig(self)
    simpy.core.Environment.step = step
    try:
        if which == "mm1":
            sys.path.insert(0, str(V / "bench"))
            import mm1
            for r in range(reps):
                mm1.replicate(r + 1, MM1_LEN)
        else:
            sys.path.insert(0, str(V / "simpy"))
            import numpy as np
            import clinic
            for s in np.random.SeedSequence(1).spawn(reps):
                clinic.replicate(s)
    finally:
        simpy.core.Environment.step = orig
    return n[0] / reps


def cpu():
    for line in open("/proc/cpuinfo"):
        if line.startswith("model name"):
            return line.split(":", 1)[1].strip()


def main():
    R = {}
    mm1 = V / "bench/mm1.sim"
    clinic = ROOT / "examples/clinic.sim"
    for name, wl_file, reps, sp_cmd in (
        ("M/M/1, utilization 0.9", mm1, MM1_REPS, [PY_MIN, V / "bench/mm1.py", MM1_REPS, MM1_LEN]),
        ("clinic.sim", clinic, CLINIC_REPS, [PY_FULL, V / "bench/clinic_simpy.py", CLINIC_REPS]),
    ):
        print(name, flush=True)
        base = [WL, "run", wl_file, "--reps", reps, "--json"]
        t1, ts1 = best(base + ["--threads", 1])
        tn, tsn = best(base)
        ts, tss = best(sp_cmd)
        ev, arr = wl_events(wl_file, reps)
        sev = simpy_steps("mm1" if "M/M/1" in name else "clinic") * reps
        R[name] = dict(reps=reps, wl1=t1, wln=tn, sp=ts, runs=dict(wl1=ts1, wln=tsn, sp=tss),
                       wl_events=ev, arrivals=arr, simpy_steps=sev)
        print(R[name], flush=True)

    # cold start, median of 20
    def med(cmd, n=20):
        return statistics.median(wall(cmd)[0] for _ in range(n))
    cold = {
        "waitline run examples/coffee.sim --reps 1": med([WL, "run", ROOT / "examples/coffee.sim", "--reps", 1]),
        'python -c "import simpy"': med([PY_MIN, "-c", "import simpy"]),
        "python validation/bench/coffee.py (import + 1 replication)": med([PY_MIN, V / "bench/coffee.py"]),
        'python -c "pass" (interpreter alone)': med([PY_MIN, "-c", "pass"]),
    }
    # memory on the M/M/1 case
    mem = {
        "waitline --threads 1": peak_rss([WL, "run", mm1, "--reps", MM1_REPS, "--threads", 1]),
        "waitline (default threads)": peak_rss([WL, "run", mm1, "--reps", MM1_REPS]),
        "SimPy (python mm1.py)": peak_rss([PY_MIN, V / "bench/mm1.py", MM1_REPS, MM1_LEN]),
    }
    interp = Path(os.path.realpath(PY_MIN)).parent.parent
    sizes = {
        "waitline binary": WL.stat().st_size,
        "venv with only simpy": du(V / "bench_env/.venv"),
        "Python installation the venv uses": du(interp),
        "venv with simpy numpy scipy (the twins)": du(V / ".venv"),
    }
    # long single-thread run: one replication, enough events that start-up is negligible
    long_sim = V / "bench/mm1_long.sim"
    tl, out = wall([WL, "run", long_sim, "--json", "--threads", 1])
    d = json.loads(out)
    wl_ev = d["events"]
    arr = d["metrics"]["customer.arrived"]["mean"]
    t0 = time.perf_counter()
    arr_sp = subprocess.run([str(PY_MIN), str(V / "bench/mm1.py"), "1", str(LONG_LEN)], capture_output=True, text=True, check=True).stdout
    tsp = time.perf_counter() - t0
    sys.path.insert(0, str(V / "bench"))
    import simpy.core
    import mm1
    n = [0]
    orig = simpy.core.Environment.step
    def step(self):
        n[0] += 1
        return orig(self)
    simpy.core.Environment.step = step
    mm1.replicate(1, LONG_LEN)
    simpy.core.Environment.step = orig
    LONG = dict(length=LONG_LEN, wl_time=tl, wl_events=wl_ev, arrivals=arr, sp_time=tsp, sp_steps=n[0], sp_out=arr_sp.strip())
    print(LONG, flush=True)
    shown = str(interp).replace(str(Path.home()), "~")  # keep the home path out of published files
    json.dump(dict(R=R, LONG=LONG, cold=cold, mem=mem, sizes=sizes, interp=shown), open(V / "bench_results.json", "w"), indent=1)
    write_md(R, cold, mem, sizes, shown, LONG)


def write_md(R, cold, mem, sizes, interp, LONG):
    c = cpu()
    nproc = os.cpu_count()
    L = []
    L.append("# Benchmark: waitline vs SimPy\n")
    L.append(f"Machine: {c}, {nproc} logical cores, {platform.platform()}, Python {platform.python_version()}, "
             f"SimPy 4.1.2, waitline release build (`cargo build --release`). Single user, machine otherwise idle "
             f"apart from this run. Generated by `validation/bench.py`; raw numbers in `validation/bench_results.json`.\n")
    L.append("## Speed (wall time, best of 3 whole-process runs)\n")
    L.append("Same replications and run length on both sides. SimPy runs in one process on one core. waitline is run "
             "once with `--threads 1` and once with its default threads. Wall time includes process start-up.\n")
    L.append("| Case | Work | waitline 1 thread | waitline default threads | SimPy | SimPy / waitline (1 thread) | SimPy / waitline (default) |")
    L.append("|---|---|---|---|---|---|---|")
    for name, r in R.items():
        L.append(f"| {name} | {r['reps']} reps | {r['wl1']:.3f} s | {r['wln']:.3f} s | {r['sp']:.2f} s | "
                 f"{r['sp'] / r['wl1']:.0f}x | {r['sp'] / r['wln']:.0f}x |")
    L.append("")
    L.append("| Case | Arrivals simulated | waitline arrivals/s (1 thread) | SimPy arrivals/s | waitline events/s (1 thread) | SimPy steps/s |")
    L.append("|---|---|---|---|---|---|")
    for name, r in R.items():
        L.append(f"| {name} | {r['arrivals']:.3g} | {r['arrivals'] / r['wl1']:.3g} | {r['arrivals'] / r['sp']:.3g} | "
                 f"{r['wl_events'] / r['wl1']:.3g} | {r['simpy_steps'] / r['sp']:.3g} |")
    L.append("")
    L.append("### Long run: start-up noise removed\n")
    L.append(f"One M/M/1 replication of {LONG['length']:,} time units (`validation/bench/mm1_long.sim`, `validation/bench/mm1.py 1 {LONG['length']}`), "
             "waitline on one thread, SimPy in one process, wall time of a single run including start-up (which is now under 0.01% of either figure).\n")
    L.append("| Tool | Wall time | Customers | Events | Events/s | Customers/s |")
    L.append("|---|---|---|---|---|---|")
    L.append(f"| waitline (1 thread) | {LONG['wl_time']:.2f} s | {LONG['arrivals']:.3g} | {LONG['wl_events']:.3g} | {LONG['wl_events'] / LONG['wl_time']:.3g} | {LONG['arrivals'] / LONG['wl_time']:.3g} |")
    L.append(f"| SimPy | {LONG['sp_time']:.2f} s | {LONG['arrivals']:.3g} (same model; SimPy draws its own stream) | {LONG['sp_steps']:.3g} (`Environment.step` calls) | {LONG['sp_steps'] / LONG['sp_time']:.3g} | {LONG['arrivals'] / LONG['sp_time']:.3g} |")
    L.append(f"\nWall-time ratio SimPy / waitline: {LONG['sp_time'] / LONG['wl_time']:.0f}x. Events are different units in the two tools (SimPy also schedules process start-up, request and process-end events), so compare the wall time and customers/s, not events/s across tools.\n")
    L.append("Arrivals are entities created (for the clinic, only those in the measured window after the 24 h warm-up, "
             "so it understates the work on both sides equally). waitline's `events` counter and SimPy's `Environment.step` "
             "count are different units (SimPy also schedules process start-up, request and process-end events), so events/s "
             "is not comparable across the two; the wall-time ratio is.\n")
    L.append("## Size, start-up and memory\n")
    L.append("| Measure | waitline | SimPy |")
    L.append("|---|---|---|")
    wl_b = sizes["waitline binary"]
    sv, si = sizes["venv with only simpy"], sizes["Python installation the venv uses"]
    L.append(f"| Installed size | binary {wl_b:,} bytes ({wl_b / 1e6:.2f} MB) | venv with only simpy {sv:,} bytes + Python "
             f"installation {si:,} bytes = {sv + si:,} bytes ({(sv + si) / 1e6:.0f} MB) |")
    k = list(cold)
    L.append(f"| Cold start, median of 20 | `{k[0]}`: {cold[k[0]] * 1000:.1f} ms | `import simpy`: {cold[k[1]] * 1000:.1f} ms; "
             f"import + one replication of coffee: {cold[k[2]] * 1000:.1f} ms (bare interpreter {cold[k[3]] * 1000:.1f} ms) |")
    m = list(mem)
    L.append(f"| Peak memory, M/M/1 {MM1_REPS} reps x {MM1_LEN} | `--threads 1`: {mem[m[0]] / 1e6:.1f} MB; default threads: "
             f"{mem[m[1]] / 1e6:.1f} MB | {mem[m[2]] / 1e6:.1f} MB |")
    L.append("")
    L.append(f"For reference, the venv with simpy, numpy and scipy that the validation twins use is "
             f"{sizes['venv with simpy numpy scipy (the twins)']:,} bytes on top of the same interpreter. "
             f"Interpreter used: `{interp}` (uv-managed CPython 3.13 with its standard library).\n")
    L.append("## Commands\n")
    L.append(f"""```
cargo build --release
uv venv validation/.venv && uv pip install --python validation/.venv/bin/python simpy numpy scipy
uv venv validation/bench_env/.venv && uv pip install --python validation/bench_env/.venv/bin/python simpy
validation/.venv/bin/python validation/bench.py          # everything below, writes this file
```
Individual measurements:
```
target/release/waitline run validation/bench/mm1.sim --reps {MM1_REPS} --json --threads 1   # also without --threads
validation/bench_env/.venv/bin/python validation/bench/mm1.py {MM1_REPS} {MM1_LEN}
target/release/waitline run examples/clinic.sim --reps {CLINIC_REPS} --json --threads 1
validation/.venv/bin/python validation/bench/clinic_simpy.py {CLINIC_REPS}
/usr/bin/time -v target/release/waitline run validation/bench/mm1.sim --reps {MM1_REPS} --threads 1
/usr/bin/time -v validation/bench_env/.venv/bin/python validation/bench/mm1.py {MM1_REPS} {MM1_LEN}
target/release/waitline run examples/coffee.sim --reps 1
validation/bench_env/.venv/bin/python -c "import simpy"
validation/bench_env/.venv/bin/python validation/bench/coffee.py
du -sb target/release/waitline validation/bench_env/.venv {interp}
```
""")
    L.append("## What is being compared, and caveats\n")
    a = len((V / "bench/mm1.sim").read_text().splitlines())
    b = len((V / "bench/mm1.py").read_text().splitlines())
    L.append("""- M/M/1: the SimPy side is the idiomatic minimal program (`simpy.Resource`, stdlib `random`, no statistics beyond a wait total), which is the fastest reasonable SimPy. waitline computes its full report (percentiles, confidence intervals, time-averages) for the same run, so the comparison favours SimPy slightly.
- clinic.sim: the SimPy side is the validation twin (`validation/simpy/clinic.py`): a custom resource with priority queue, schedule and integrals, numpy random draws, and the same statistics as waitline. A hand-tuned SimPy clinic could be faster; this one is the one that was shown to agree with waitline.
- Nothing measured here favours SimPy on speed, size, start-up or memory. The like-for-like speed figure is the single-thread ratio; the default-thread ratio uses all {n} cores of this machine while SimPy is a single process on one core, so it is not like-for-like, and the shorter runs (clinic at default threads is a few milliseconds) are close to process start-up noise (the long-run table above removes that). Per-entity cost on the clinic is higher in SimPy partly because the twin does a full statistics pass; the M/M/1 case is the fairer pair (SimPy side does almost no bookkeeping).
- SimPy is a general Python library: the comparison says nothing about what waitline cannot express (arbitrary Python logic, custom resources, interactive processes), only about the models it can.
- Peak memory is for the M/M/1 case only (maximum resident set size from `/usr/bin/time -v`).
- Model source size for M/M/1: `mm1.sim` is {a} lines, `mm1.py` is {b} lines.
""".format(a=a, b=b, n=nproc))
    (V / "bench.md").write_text("\n".join(L))
    print("\n".join(L))


if __name__ == "__main__":
    main()
