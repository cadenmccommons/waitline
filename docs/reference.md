# waitline language reference

A model is a plain-text file (`.sim`). It declares resources, the things that arrive, the steps each arrival goes through, and how long to run. `#` starts a comment. Statements end at a newline or `;`. Blocks use `{ }`.

```
# Coffee shop: is a second barista worth it?
unit min
let baristas = 1

resource barista baristas

arrive customer every exp(2) {
  use barista for tri(1, 1.5, 3)
}

run 8h reps 1000
```

## Top-level statements

| Statement | Meaning |
|---|---|
| `unit U` | Time unit for bare numbers and for all output. `s`, `min`, `h` or `d` (also `sec`, `hr`, `day`). Default `min`. |
| `let NAME = EXPR` | Named constant. Override at run time with `--set NAME=VALUE`. May use earlier `let`s, numbers, durations and arithmetic; no random draws. |
| `resource NAME CAP [lifo]` | A pool of `CAP` identical units (servers, machines, beds). `CAP` is a whole number or a `let`. |
| `resource NAME schedule { T: N, ... } [repeat D] [lifo]` | Capacity that changes over time. First `T` must be `0`. With `repeat D` the table restarts every `D`; without it the last value holds. When capacity drops, units in use finish their current work. |
| `arrive NAME every EXPR [first EXPR] [limit N] [until D] { steps }` | Creates a `NAME` entity, then waits `EXPR` before the next. `EXPR` is re-evaluated each time, so `exp(2)` gives random gaps. |
| `arrive NAME rate { T: R, ... } [repeat D] [limit N] [until D] { steps }` | Random (Poisson) arrivals at a rate that changes over time. `R` is `20 per h` or a bare number (per model unit). Same table rules as `schedule`. |
| `process NAME { steps }` | A named sequence of steps, reached with `goto NAME`. |
| `run D [warmup D] [reps N] [seed N]` | Simulate `D` of model time, `N` independent replications (default 100, seed 1). Statistics are reset at `warmup`. `seed` is a whole number from 0 to 9007199254740992 (2^53); `--seed` has the same limit. |
| `run until done [reps N] [seed N]` | Run until nothing is left to happen. Every `arrive` needs a `limit` or `until`. Reports the finish time. |

Exactly one `run` statement is required.

`first` is the time of the first arrival; the default is one `every` gap after time 0. `limit` caps the number of arrivals. `until` stops arrivals after that time.

## Steps

| Step | Meaning |
|---|---|
| `seize R [N] [priority EXPR] [maxwait EXPR { steps }]` | Take `N` units of `R` (default 1), waiting in its queue if needed. |
| `delay EXPR` | Wait. |
| `release R [N]` | Give units back. |
| `use R [N] [priority EXPR] [maxwait EXPR { steps }] for EXPR` | Short for `seize`, `delay`, `release`. |
| `set NAME = EXPR` | Set a numeric attribute on this entity. Attributes start at 0. |
| `record NAME = EXPR` | Add one observation to a named statistic. |
| `branch { P% { steps } ... [else { steps }] }` | Pick one arm at random. Percentages may sum to less than 100; the remainder goes to `else`, or straight on if there is no `else`. |
| `if EXPR { steps } [else if EXPR { steps }] [else { steps }]` | Conditional. Zero is false, anything else is true. |
| `goto PROCESS` | Continue in a named process. Does not return. |
| `leave [LABEL]` | The entity leaves the system, counted under `LABEL` (default `done`). |

Reaching the end of an `arrive` or `process` block is the same as `leave`. `leave` releases anything the entity still holds (with a warning).

Queue order is lowest `priority` number first (default 0), then first come first served (`lifo`: last come first served). The entity at the head of the queue is never skipped, even if a later one needs fewer units.

`maxwait`: if the entity is still queued after that long it gives up and runs the block instead. The block must end in `leave` or `goto`.

## Expressions

Numbers (`3`, `1.5`, `2e3`), durations (`90s`, `2 min`, `1.5h`, `2d`), percentages (`30%` is 0.3), `let` names, attribute names and:

| | |
|---|---|
| Arithmetic | `+ - * / %`, unary `-`, parentheses |
| Comparison | `< <= > >= == !=` (give 1 or 0) |
| Logic | `and`, `or`, `not` |
| Clock | `now` (current time), `age` (time since this entity arrived) |
| State | `queue(R)` waiting, `busy(R)` units in use, `idle(R)` free units, `capacity(R)`, `wip(A)` entities of arrival `A` in the system |
| Maths | `min(a, b, ...)`, `max(a, b, ...)`, `abs(x)`, `floor(x)`, `ceil(x)`, `round(x)` |

A duration is a number followed by a unit and is converted to the model unit. A bare number in a time position is already in the model unit.

## Random draws

Each call draws a fresh value. Arguments can be any expression, except `pick` weights, which are constants.

| Call | Distribution |
|---|---|
| `exp(mean)` | Exponential |
| `uniform(lo, hi)` | Uniform |
| `tri(lo, mode, hi)` | Triangular |
| `normal(mean, sd)` | Normal |
| `lognormal(mean, sd)` | Lognormal with that mean and standard deviation (of the value itself, not of its log) |
| `erlang(mean, k)` | Erlang with `k` phases and that overall mean |
| `gamma(shape, scale)` | Gamma |
| `weibull(shape, scale)` | Weibull |
| `pick(v1: w1, v2: w2, ...)` | One of the values, with the given relative weights |

A negative value used as a wait is treated as 0 and counted in a warning.

## Reading the output

Reported without `record`: per arrival `arrived`, `left` (and per label), `in system at end`, `wip` (time-average number in the system), `time in system`; per resource `utilization`, queue length, `wait`, `served`, `reneged`.

Each number is the mean over replications of that replication's value; `±` is the 95% confidence half-width across replications, so counts can be fractional. In `run`, `max` and `min` are extremes over all replications. Percentiles (`p50`, `p90`, `p99`) are taken within each replication, then averaged. `time in system` covers every entity that left, under any label. After a warm-up `left` can exceed `arrived` (entities that arrived earlier).

A `record` adds one observation each time an entity executes it. For a once-per-replication quantity use `--chance` on a metric, with a plain number in the model unit: `--chance 'finish_time > 1560'` (`26h` is not valid).

Metric names (`--metric`, `--chance`, JSON): `ARRIVAL.time_in_system.mean`, `ARRIVAL.left.LABEL`, `RESOURCE.utilization`, `RESOURCE.wait.p90`, `RESOURCE.queue_length.avg`, `RECORD.mean`, `finish_time`. `waitline run FILE --json` lists all. In `trace`, `L8` is line 8 of the model.

## Recipes

Give up if the line is long (balking):
```
if queue(barista) >= 8 { leave balked }
```

Give up after waiting too long (reneging):
```
use barista maxwait exp(5) { leave reneged } for tri(1, 1.5, 3)
```

Route by chance, and measure a stretch of the journey:
```
arrive patient every exp(6) {
  use nurse for tri(2, 4, 8)
  record door_to_doctor_start = age
  branch {
    25% { goto urgent }
    else { use doctor for exp(12) }
  }
}
process urgent { use doctor priority -1 for exp(25) }
```

Machine breakdowns (a breakdown is an arrival that takes the machine ahead of the jobs waiting; the job in progress finishes first). Breakdowns are arrivals themselves: they count in the machine's `served` and `wait` and get their own block. `record` on the jobs gives the jobs' wait alone:
```
arrive breakdown every exp(8h) { use machine priority -1 for exp(30) }
```

Shifts and a morning rush:
```
resource barista schedule { 0h: 1, 2h: 3, 5h: 1 } repeat 24h
arrive customer rate { 0h: 20 per h, 2h: 70 per h, 5h: 25 per h } repeat 24h { use barista for exp(1.5) }
```

A fixed batch of work, and how long it takes to clear:
```
arrive order every 0 first 0 limit 500 { use packer for uniform(2, 4) }
run until done reps 200
```

Chance that a batch takes too long (`finish_time` is when the last entity leaves; the value is a plain number in the model unit):
```
arrive order every 0 first 0 limit 500 { use packer for uniform(2, 4) }
run until done reps 2000
```
```
waitline run FILE --chance 'finish_time > 1560'
```

## Commands

```
waitline run FILE [--set NAME=VALUE]... [--reps N] [--seed N] [--metric NAME]... [--chance 'METRIC OP VALUE']... [--json]
waitline check FILE [--json]
waitline compare FILE --vary NAME=V1,V2,... [--vary ...] [--set ...] [--reps N] [--seed N] [--json]
waitline trace FILE [--set ...] [--seed N] [--rep N] [--limit N] [--from T]
waitline docs
waitline mcp
```

`FILE` may be `-` for standard input. `--set` and `--vary` values are plain numbers in the model unit. `--metric` shows only that metric or dotted prefix. `--chance` reports the fraction of replications meeting the condition (`OP` is `<`, `<=`, `>` or `>=`) with a 95% interval. Over MCP the same options are tool arguments: `set`, `vary`, `reps`, `seed`, `metrics`, `chance`. `compare` runs every combination of the `--vary` values on the same random numbers and reports each difference from the first combination with a confidence interval. `trace` prints the event log of one replication. `mcp` serves the same commands as tools over the Model Context Protocol on standard input and output.

Exit codes: 0 success, 1 the model has errors, 2 bad command line, 3 the simulation failed while running.
