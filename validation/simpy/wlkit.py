"""Small kit used by the SimPy models in this directory.

SimPy supplies the clock, event heap and processes. The resource is custom
because docs/semantics.md asks for things simpy.Resource does not do: strict
head-of-line blocking for multi-unit requests, priority then FIFO (or LIFO)
order, capacity that changes over time while busy units finish their work,
and time-integrals of busy units / capacity / queue length.

Statistic names follow `waitline run --json` so the two sides can be joined
by key.
"""
import bisect
import itertools

import numpy as np
import simpy


class Req:
    __slots__ = ("n", "key", "ev", "t0", "granted")


class Res:
    def __init__(self, m, name, cap=None, sched=None, repeat=None, lifo=False):
        self.m, self.name, self.lifo = m, name, lifo
        self.sched, self.repeat = sched, repeat
        self.cap = sched[0][1] if sched else cap
        self.busy, self.q, self.seq = 0, [], itertools.count()
        self.last = 0.0
        self.reset()
        if sched:
            m.env.process(self._schedule())

    def reset(self):
        self._acc()
        self.busy_i = self.cap_i = self.q_i = 0.0
        self.qmax = len(self.q)
        self.waits, self.served, self.reneged = [], 0, 0

    def _acc(self):
        dt = self.m.env.now - self.last
        if dt:
            self.busy_i += min(self.busy, self.cap) * dt
            self.cap_i += self.cap * dt
            self.q_i += len(self.q) * dt
            self.last = self.m.env.now

    def _schedule(self):
        env, k = self.m.env, 0
        while True:
            for t, c in self.sched:
                at = k * self.repeat + t if self.repeat else t
                if at > env.now:
                    yield env.timeout(at - env.now)
                self._acc()
                self.cap = c
                self._serve()
            if not self.repeat:
                return
            k += 1

    def request(self, n=1, prio=0):
        self._acc()
        r = Req()
        r.n, r.ev, r.t0, r.granted = n, self.m.env.event(), self.m.env.now, False
        s = next(self.seq)
        r.key = (prio, -s if self.lifo else s)
        bisect.insort(self.q, r, key=lambda x: x.key)
        self._serve()
        self.qmax = max(self.qmax, len(self.q))
        return r

    def _serve(self):
        while self.q and self.q[0].n <= self.cap - self.busy:
            r = self.q.pop(0)
            self.busy += r.n
            self.waits.append(self.m.env.now - r.t0)
            self.served += 1
            r.granted = True
            r.ev.succeed()

    def release(self, n=1):
        self._acc()
        self.busy -= n
        assert self.busy >= 0
        self._serve()

    def cancel(self, r):
        self._acc()
        self.q.remove(r)
        self.reneged += 1
        self._serve()

    def queue(self):
        return len(self.q)


class Level:
    """Time-average of a count (entities in system)."""

    def __init__(self, m):
        self.m, self.v, self.last, self.integral = m, 0, 0.0, 0.0

    def add(self, d):
        self.integral += self.v * (self.m.env.now - self.last)
        self.last = self.m.env.now
        self.v += d

    def reset(self):
        self.add(0)
        self.integral = 0.0


class Entity:
    def __init__(self, m, kind):
        self.kind, self.t0, self.a = kind, m.env.now, {}

    def __getitem__(self, k):
        return self.a.get(k, 0)

    def __setitem__(self, k, v):
        self.a[k] = v


class Model:
    """One replication."""

    def __init__(self, seed, length=None, warmup=0.0, labels=("done",)):
        self.env = simpy.Environment()
        self.rng = np.random.default_rng(seed)
        self.length, self.warmup, self.labels = length, warmup, labels
        self.res, self.wip, self.arrived, self.left = {}, {}, {}, {}
        self.tis, self.records = {}, {}
        self.finish = 0.0
        self.snap = None
        if warmup:
            self.env.process(self._warm())

    def _warm(self):
        yield self.env.timeout(self.warmup)
        for r in self.res.values():
            r.reset()
        for k in self.wip:
            self.wip[k].reset()
            self.arrived[k] = 0
            self.left[k] = dict.fromkeys(self._labels(k), 0)
            self.tis[k] = []
        self.records = {k: [] for k in self.records}

    def resource(self, name, *a, **kw):
        self.res[name] = Res(self, name, *a, **kw)
        return self.res[name]

    def _kind(self, k):
        if k not in self.wip:
            self.wip[k] = Level(self)
            self.arrived[k] = 0
            self.left[k] = dict.fromkeys(self._labels(k), 0)
            self.tis[k] = []

    def _labels(self, k):
        return self.labels[k] if isinstance(self.labels, dict) else self.labels

    # --- random draws (waitline's parameterisations) ---
    def exp(self, mean):
        return self.rng.exponential(mean)

    def uniform(self, lo, hi):
        return self.rng.uniform(lo, hi)

    def tri(self, lo, mode, hi):
        return self.rng.triangular(lo, mode, hi)

    def lognormal(self, mean, sd):
        s2 = np.log(1 + (sd / mean) ** 2)
        return self.rng.lognormal(np.log(mean) - s2 / 2, np.sqrt(s2))

    def gamma(self, shape, scale):
        return self.rng.gamma(shape, scale)

    def erlang(self, mean, k):
        return self.rng.gamma(k, mean / k)

    def pick(self, pairs):
        w = np.array([w for _, w in pairs], float)
        return pairs[self.rng.choice(len(pairs), p=w / w.sum())][0]

    def branch(self, *pcts):
        """Index of the chosen arm, or len(pcts) for the remainder."""
        u, c = self.rng.random(), 0.0
        for i, p in enumerate(pcts):
            c += p
            if u < c:
                return i
        return len(pcts)

    # --- entities ---
    def new(self, kind):
        self._kind(kind)
        e = Entity(self, kind)
        self.arrived[kind] += 1
        self.wip[kind].add(1)
        return e

    def leave(self, e, label="done"):
        self.left[e.kind][label] = self.left[e.kind].get(label, 0) + 1
        self.tis[e.kind].append(self.env.now - e.t0)
        self.wip[e.kind].add(-1)
        self.finish = self.env.now
        if self.length is None:  # until done: time averages end at the last non-capacity event
            for r in self.res.values():
                r._acc()
            self.snap = ({n: (r.busy_i, r.cap_i, r.q_i) for n, r in self.res.items()},
                         {k: lv.integral for k, lv in self.wip.items()})

    def record(self, name, v):
        self.records.setdefault(name, []).append(v)

    # --- steps ---
    def seize(self, res, n=1, prio=0, maxwait=None):
        """Generator returning True if granted, False if the entity reneged."""
        r = res.request(n, prio)
        if r.granted:
            return True
        if maxwait is None:
            yield r.ev
            return True
        yield r.ev | self.env.timeout(maxwait)
        if r.granted:
            return True
        res.cancel(r)
        return False

    def use(self, res, dur, n=1, prio=0, maxwait=None):
        ok = yield from self.seize(res, n, prio, maxwait)
        if not ok:
            return False
        yield self.env.timeout(dur)
        res.release(n)
        return True

    # --- arrivals ---
    def every(self, kind, gap, body, first=None, limit=None, until=None):
        """gap is a callable returning the next gap."""
        self._kind(kind)

        def gen():
            t = first if first is not None else gap()
            count = 0
            while True:
                if t > self.env.now:
                    yield self.env.timeout(t - self.env.now)
                if until is not None and self.env.now > until:
                    return
                if self.length is not None and self.env.now >= self.length:
                    return
                self.env.process(body(self.new(kind)))
                count += 1
                if limit is not None and count >= limit:
                    return
                t = self.env.now + max(gap(), 0.0)
        self.env.process(gen())

    def rate(self, kind, table, repeat, body):
        """Non-homogeneous Poisson arrivals by thinning. table: [(t, per-unit-rate)]."""
        self._kind(kind)
        top = max(r for _, r in table)
        times = [t for t, _ in table]

        def at(t):
            if repeat:
                t = t % repeat
            return table[bisect.bisect_right(times, t) - 1][1]

        def gen():
            while True:
                yield self.env.timeout(self.rng.exponential(1.0 / top))
                if self.length is not None and self.env.now >= self.length:
                    return
                if self.rng.random() * top < at(self.env.now):
                    self.env.process(body(self.new(kind)))
        self.env.process(gen())

    # --- run and report ---
    def run(self):
        if self.length is None:
            self.env.run()
            end = self.env.now
        else:
            self.env.run(until=self.length)
            end = self.length
        for r in self.res.values():
            r._acc()
        for lv in self.wip.values():
            lv.add(0)
        busy_c = {n: (r.busy_i, r.cap_i, r.q_i) for n, r in self.res.items()}
        wip_c = {k: lv.integral for k, lv in self.wip.items()}
        if self.length is None:
            end = self.finish
            busy_c, wip_c = self.snap if self.snap else ({n: (0, 0, 0) for n in self.res}, {k: 0 for k in self.wip})
        span = end - self.warmup
        out = {}
        for k in self.wip:
            out[f"{k}.arrived"] = self.arrived[k]
            out[f"{k}.left"] = sum(self.left[k].values())
            for lab in self._labels(k):
                out[f"{k}.left.{lab}"] = self.left[k].get(lab, 0)
            out[f"{k}.in_system_at_end"] = self.wip[k].v
            out[f"{k}.wip"] = wip_c[k] / span
            obs(out, f"{k}.time_in_system", self.tis[k])
        for n, r in self.res.items():
            bi, ci_, qi = busy_c[n]
            out[f"{n}.utilization"] = bi / ci_
            out[f"{n}.queue_length.avg"] = qi / span
            out[f"{n}.queue_length.max"] = r.qmax
            obs(out, f"{n}.wait", r.waits)
            out[f"{n}.served"] = r.served
            out[f"{n}.reneged"] = r.reneged
        for k, v in self.records.items():
            obs(out, k, v)
        if self.length is None:
            out["finish_time"] = self.finish
        return out


def obs(out, name, xs):
    out[f"{name}.count"] = len(xs)
    if xs:
        a = np.asarray(xs, float)
        out[f"{name}.mean"] = a.mean()
        out[f"{name}.sd"] = a.std(ddof=1) if len(a) > 1 else float("nan")
        out[f"{name}.min"], out[f"{name}.max"] = a.min(), a.max()
        for p, q in ((50, "p50"), (90, "p90"), (99, "p99")):
            out[f"{name}.{q}"] = np.percentile(a, p)
