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
| `run D [warmup D] [reps N] [seed N]` | Simulate `D` of model time, `N` independent replications (1 to 1000000, default 100). Statistics are reset at `warmup`. `seed` (default 1) is a whole number up to 2^53, as is `--seed`. |
| `run until done [reps N] [seed N]` | Run until nothing is left to happen (no `warmup`). Every `arrive` needs a `limit` or `until`. Reports `finish_time`; time averages end there. |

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
| Arithmetic | `+ - * / %`, unary `-`, parentheses. `%` after a number is a percent sign unless an operand follows (`50% - 10%` is 0.4); remainder by a negative needs parens: `50 % (-3)` |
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

Each number is the mean over replications of that replication's value; `±` is the 95% confidence half-width across replications, so counts can be fractional. In `run`, `max` and `min` are extremes over all replications. Percentiles (`p50`, `p90`, `p99`) are taken within each replication, then averaged; the exception is `finish_time`, whose p5/p50/p95 (JSON `across_reps`) are across replications. `time in system` covers every entity that left, under any label. After a warm-up `left` can exceed `arrived` (entities that arrived earlier).

A `record` adds one observation each time an entity executes it. For a once-per-replication quantity use `--chance` on a metric, with a plain number in the model unit (`'finish_time > 1510'`, not `25h`).

Metric names (`--metric`, `--chance`, JSON) use your own names (`customer.left`): `ARRIVAL.time_in_system.mean`, `ARRIVAL.left.LABEL`, `RESOURCE.utilization`, `RESOURCE.wait.p90`, `RESOURCE.queue_length.avg`, `RECORD.mean`, `finish_time`. `waitline run FILE --json` lists all. In `trace`, `L8` is line 8 of the model.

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

Machine breakdowns (an arrival that takes the machine ahead of waiting jobs; the job in progress finishes first). Breakdowns count in the machine's `served` and `wait`; `record` on the jobs gives their wait alone:
```
arrive breakdown every exp(8h) { use machine priority -1 for exp(30) }
```

Shifts and a morning rush:
```
resource barista schedule { 0h: 1, 2h: 3, 5h: 1 } repeat 24h
arrive customer rate { 0h: 20 per h, 2h: 70 per h, 5h: 25 per h } repeat 24h { use barista for exp(1.5) }
```

A fixed batch of work, how long it takes to clear, and the chance it takes over 1510 (500 orders average 1500, sd 13):
```
resource packer 1
arrive order every 0 first 0 limit 500 { use packer for uniform(2, 4) }
run until done reps 2000
```
```
waitline run FILE [--set NAME=VALUE]... [--reps N] [--seed N] [--threads N] [--metric NAME]... [--chance 'METRIC OP VALUE']... [--json [--per-rep]] [--time-limit SECS] [--max-observations N]
waitline check FILE [--set ...] [--json]
waitline compare FILE --vary NAME=V1,V2,... [--vary ...] [--set ...] [--reps N] [--seed N] [--threads N] [--metric NAME]... [--all] [--json] [--time-limit SECS] [--max-observations N]
waitline trace FILE [--set ...] [--seed N] [--rep N] [--limit N] [--from T] [--json] [--time-limit SECS]
waitline docs
waitline mcp
```

`FILE` may be `-` for standard input; it must be a regular file of at most 8 MiB. `--set` and `--vary` values are plain numbers in the model unit (a `--vary` name can appear once; at most 64 combinations). `--metric` shows only that metric or dotted prefix. `--chance` reports the fraction of replications meeting the condition (`OP` is `<`, `<=`, `>` or `>=`) with a 95% interval. `compare` runs every combination of the `--vary` values on the same random numbers and reports each difference from the first with a confidence interval; `*` after a difference marks one that uses fewer replications. `trace` prints the event log of one replication. `mcp` serves these commands as tools (arguments: `set`, `vary`, `reps`, `seed`, `metrics`, `chance`, `time_limit`). A run stops with exit 3 after `--time-limit` seconds or when more than `--max-observations` (default 100000000) values are stored at once.

Exit codes: 0 success, 1 the model has errors, 2 bad command line, 3 the simulation failed while running.
