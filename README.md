# waitline

waitline is a discrete-event simulation engine for AI agents. Discrete-event simulation answers questions like "how long will customers wait if I add a second barista?": you describe a system where things arrive, wait for resources and get served, and the program plays it out many times with random timing and reports averages with confidence intervals. waitline is a single 1.1 MB Rust binary with its own small model language. An AI agent (or a person) writes a short text model, runs it from the command line or over MCP, and gets numbers back.

## Example

`examples/coffee.sim`:

```
# Coffee shop: is a second barista worth it?
# Try: waitline compare examples/coffee.sim --vary baristas=1,2
unit min
let baristas = 1

resource barista baristas

arrive customer every exp(2) {
  use barista for tri(1, 1.5, 3)
}

run 8h reps 1000
```

A customer arrives on average every 2 minutes and takes between 1 and 3 minutes at the barista. The model runs an 8 hour day 1000 times.

```
$ waitline run examples/coffee.sim
waitline 0.1.0 | examples/coffee.sim | run 480 min x 1000 reps | warmup 0 | seed 1 | times in min | ± = 95% CI
params: baristas=1

customer
  arrived 239.5  left 233.8  in system at end 5.718  wip 4.762 ±0.163
  time in system  mean 9.372 ±0.2866  sd 5.851  p50 8.371  p90 17.89  p99 22.83  max 69.32

barista (capacity 1)
  utilization 0.8941 ±0.003226  queue avg 3.868 ±0.1608  queue max 39
  wait  mean 7.547 ±0.2863  sd 5.845  p50 6.53  p90 16.05  p99 21.02  max 68.04
  served 234.7  reneged 0
```

Now the same model with one and with two baristas:

```
$ waitline compare examples/coffee.sim --vary baristas=1,2
waitline 0.1.0 | examples/coffee.sim | compare 2 scenarios | run 480 min x 1000 reps | seed 1 | times in min | common random numbers | ± = 95% CI
A: baristas=1 (baseline)
B: baristas=2

metric                         A        B        B-A
customer.left                  233.8    238.4    4.654 ±0.3252 *
customer.time_in_system.mean   9.372    2.096    -7.276 ±0.2834 *
barista.utilization            0.8941   0.4559   -0.4381 ±0.001567 *
barista.queue_length.avg       3.868    0.1331   -3.735 ±0.1589 *
barista.wait.mean              7.547    0.2638   -7.283 ±0.2835 *
* difference is distinguishable from 0 at 95% confidence
```

A second barista cuts the average wait from 7.5 to 0.26 minutes, and the interval on that difference (7.28 ± 0.28) is far from zero.

## Why it exists

Most simulation packages are GUI programs (Arena, Simio) or libraries where the user writes and debugs a program (SimPy). Neither is a good fit for an AI agent that needs to try a model, read the result and adjust. With waitline:

- A model is a dozen lines of text. The whole language fits in one page of reference.
- Errors come back with a line, a caret and a suggestion:

```
$ waitline check bad.sim
error[E012]: unknown resource `barist`
 --> bad.sim:4:7
  |
4 |   use barist for tri(1, 1.5, 3)
  |       ^^^^^^ did you mean `barista`?
```

- Runs are deterministic for a seed: the same model, parameters, seed and replication count give identical results on every platform and for every thread count.
- `compare` runs every scenario on common random numbers, so two scenarios see the same random draws wherever the model structure allows it. A small difference between them shows up with few replications.

Prior art: SimPy MCP wrappers and YAML-driven simulators exist. I did not find another standalone engine with its own model language and an MCP server designed for agents, but I may have missed one.

## Install

waitline needs a recent stable Rust (the crate uses edition 2024; I build and test it with 1.98). There is no published crate, so build from a checkout:

```
cargo install --path .
```

or build in place and use `target/release/waitline`:

```
cargo build --release
```

The only dependencies are `libm` and `serde_json`.

## Commands

| Command | What it does |
|---|---|
| `run FILE` | Simulate and print statistics with 95% confidence intervals |
| `check FILE` | Validate the model and change nothing |
| `compare FILE --vary NAME=V1,V2` | Run scenarios on shared random numbers and show differences from the first |
| `trace FILE` | Print the event log of one replication |
| `docs` | Print the language reference |
| `mcp` | Serve the commands as tools over MCP on stdin and stdout |

`FILE` may be `-` for standard input. Exit codes: 0 success, 1 the model has errors, 2 bad command line, 3 the simulation failed while running.

Override a `let` value without editing the file, and ask for one metric:

```
$ waitline run examples/coffee.sim --set baristas=2 --metric barista.utilization --reps 200
waitline 0.1.0 | examples/coffee.sim | run 480 min x 200 reps | warmup 0 | seed 1 | times in min | ± = 95% CI
barista.utilization  mean 0.4535 ±0.004202  min 0.3448  max 0.53  (200 replications)
```

Ask for the chance that a condition holds, here that a day's average time in the shop is over 10 minutes, with a 95% interval:

```
$ waitline run examples/coffee.sim --chance 'customer.time_in_system.mean > 10' --reps 200
...
chance
  customer.time_in_system.mean > 10: 0.295 (95% CI 0.236 to 0.362; 59 of 200 replications)
```

`--json` prints the same results as JSON, with `--per-rep` adding every replication:

```
$ waitline run examples/coffee.sim --json --reps 20
{"waitline":"0.1.0","model":"examples/coffee.sim","unit":"min","reps":20,"seed":1,"length":480.0,...
```

## Using it from an AI agent

`waitline mcp` serves the commands over the Model Context Protocol (stdio, JSON-RPC). Install the binary first, then register it.

Claude Code:

```
claude mcp add waitline -- waitline mcp
```

Claude Desktop and most other clients take a JSON config:

```json
{
  "mcpServers": {
    "waitline": { "command": "waitline", "args": ["mcp"] }
  }
}
```

Any client that launches a stdio server works the same way: command `waitline`, argument `mcp`.

There are five tools: `docs`, `check`, `run`, `compare` and `trace`. Every tool except `docs` takes `model` (the model source text) or `path` (a file to read). A model with errors comes back as a tool error whose text is the rendered diagnostics, so the agent can fix it and retry. `waitline docs` prints the whole language reference in about 9,500 characters, so an agent can learn the language in one call. Details are in [docs/mcp.md](docs/mcp.md).

## The language

A richer model: a triage nurse, a doctor on a shift schedule, urgent patients with priority, and patients who give up waiting.

```
# Walk-in clinic: a nurse sorts patients, doctors work in shifts.
unit min
let nurses = 1
resource nurse nurses
resource doctor schedule { 0h: 1, 8h: 2, 20h: 1 } repeat 24h

arrive patient rate { 0h: 3 per h, 8h: 6 per h, 20h: 3 per h } repeat 24h {
  if queue(nurse) >= 6 { leave balked }
  use nurse for tri(2, 4, 8)
  branch {
    15% { goto urgent }
    else { use doctor maxwait exp(60) { leave gave_up } for exp(12) }
  }
}

process urgent { use doctor priority -1 for exp(20) }

run 72h warmup 24h reps 200
```

`schedule` changes a resource's capacity over time, `rate` makes arrivals follow a time-varying Poisson rate, `branch` picks an arm by percentage, `maxwait` makes an entity give up after waiting too long, and `priority` lets a lower number jump the queue. The other statements are `seize`, `delay`, `release`, `set`, `record`, `if`, `goto` and `leave`; random draws are `exp`, `uniform`, `tri`, `normal`, `lognormal`, `erlang`, `gamma`, `weibull` and `pick`. The full language is in [docs/reference.md](docs/reference.md), and the exact rules (queue order, random streams, how statistics are collected) are in [docs/semantics.md](docs/semantics.md).

## Is it correct?

I checked it three ways.

**Queueing theory.** [validation/theory.md](validation/theory.md) compares the simulation with closed-form results in 95 comparisons: M/M/1 at three loads, M/M/1 percentiles, M/M/2, M/M/5, M/G/1 with nine service distributions, M/M/1/K, Erlang B, M/M/1 with reneging, priority queues (Cobham), a Jackson tandem with feedback, M/M/inf, non-homogeneous Poisson arrivals, LIFO versus FIFO, an exact capacity schedule, a run-until-done batch, and the coverage of the 95% interval itself. A row passes when the simulated mean is within 2 half-widths of theory and the half-width is at most 2% of theory (0.005 for fractions). All 95 of 95 pass. A sample:

| case | metric | theory | simulated | 95% half-width | pass |
|---|---|---:|---:|---:|:-:|
| M/M/1 rho=0.8 | server.wait.mean | 4.00000 | 3.99604 | 0.01608 | yes |
| M/M/1 rho=0.95 | server.wait.mean | 19.00000 | 18.94041 | 0.09765 | yes |
| M/M/5 | server.wait.mean | 0.55411 | 0.55463 | 0.00192 | yes |
| M/G/1 lognormal(1,1) | server.wait.mean | 2.33333 | 2.33622 | 0.00785 | yes |
| M/M/3/3 Erlang B | blocking fraction | 0.28217 | 0.28219 | 0.00014 | yes |
| M/M/1 priority (Cobham) | wait_lo.mean | 5.71429 | 5.71604 | 0.01266 | yes |
| 95% CI calibration (400 experiments) | coverage of mean time_in_system | 0.95000 | 0.95000 | 0.02136 | yes |

**SimPy cross-check.** Models with no closed-form answer (`examples/clinic.sim`, `callcenter.sim`, `jobshop.sim`, `warehouse.sim`) were each written a second time in SimPy and compared metric by metric ([validation/simpy.md](validation/simpy.md)). With every distribution replaced by a constant, the two implementations agree to a relative 1e-9 on every metric, and the worst difference was 1.0e-14. With random draws, 1000 replications on each side agree statistically, with the largest absolute t statistic 3.22 against a limit of 3.5 (that metric fell below 1.1 on reruns with fresh seeds and more replications). Building the SimPy twins turned up two defects in waitline (an entity inherited attribute values from an earlier one, and a per-label count was missing); both are fixed.

**Tests and audits.** The test suite has 223 tests, covering the language, the engine, the CLI, the MCP server and the theory cases. Two independent audits were run against the code. Their defects were fixed, each with a regression test in `tests/regress.rs`.

## Speed and size

One thread of waitline against SimPy, from [validation/bench.md](validation/bench.md):

| Measure | waitline | SimPy |
|---|---|---|
| One M/M/1 replication of 8,000,000 time units, wall time | 1.34 s | 34.96 s |
| Cold start, median of 20 | 0.9 ms (`run examples/coffee.sim --reps 1`) | 39.0 ms (`import simpy`) |
| Peak memory, M/M/1 400 reps x 5000, one thread | 3.9 MB | 30.5 MB |
| Size on disk | 1,119,840 bytes (binary) | 110,441,033 bytes (Python plus simpy) |

The wall-time ratio on that long run is 26x. Caveats: the SimPy side is an untuned twin I wrote (the idiomatic minimal M/M/1 program, and a statistics-heavy twin for the clinic), so a hand-tuned SimPy model could be faster. Event counts mean different things in the two tools, so I compare wall time and customers per second, not events per second. Everything was measured on one machine. The table is single thread; waitline uses all cores by default, which is faster still.

## Limits

- No animation and no GUI.
- No continuous or agent-based simulation; it is discrete-event only.
- No transporters or conveyors.
- No batching or matching of entities.
- Entities interact only through resources and shared state such as `queue(R)` and `wip(A)`; they cannot signal, hold or wait for each other directly.
- No fitting of input distributions to data.
- No optimisation search. `compare --vary` runs a grid of up to 64 scenarios.
- It is version 0.1.0 and the language may still change.

## License

MIT. See [LICENSE](LICENSE).
