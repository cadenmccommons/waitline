"""SimPy twin of examples/jobshop.sim (and validation/det/jobshop_det.sim).

Attributes start at 0 for every new entity, as docs/reference.md says."""
from math import floor

from wlkit import Model

LABELS = {"job": (), "lathe_breakdown": (), "mill_breakdown": (), "drill_breakdown": ()}
LENGTH, WARMUP = 14400.0, 1440.0


def replicate(seed, det=False):
    m = Model(seed, LENGTH, WARMUP, LABELS)
    lathe = m.resource("lathe", cap=2)
    mill = m.resource("mill", cap=1)
    drill = m.resource("drill", cap=1)
    env = m.env
    D = (lambda c, x: c) if det else (lambda c, x: x())  # constant or draw

    def route(e):
        k = e["kind"]
        if k == 1:
            yield from m.use(lathe, D(15.3, lambda: m.tri(10, 15, 25)), prio=0)
            yield from m.use(mill, D(12.1, lambda: m.exp(18)))
        elif k == 2:
            yield from m.use(mill, D(10.3, lambda: m.exp(10)))
            yield from m.use(drill, D(12.4, lambda: m.uniform(8, 16)))
            yield from m.use(lathe, D(12.2, lambda: m.exp(12)))
        else:
            yield from m.use(drill, D(12.1, lambda: m.exp(12)), prio=-1)
            yield from m.use(lathe, D(12.7, lambda: m.tri(8, 12, 20)), prio=-1)
            yield from m.use(mill, D(9.1, lambda: m.exp(9)), prio=-1)
        yield from inspect(e)

    def inspect(e):
        yield env.timeout(3)
        if (e["t"] % 4 == 0) if det else (m.branch(0.15) == 0):
            if e["reworks"] < 2:
                e["reworks"] = e["reworks"] + 1
                m.record("rework_after", env.now - e.t0)
                yield from route(e)
                return
        m.record("shop_time", env.now - e.t0)
        m.leave(e, "shipped")

    def job(e):
        e["reworks"] = 0
        if det:
            e["t"] = floor(env.now * 1.37) % 10
            e["kind"] = 1 + (e["t"] >= 5) + (e["t"] >= 8)
        else:
            e["kind"] = (1, 2, 3)[m.branch(0.5, 0.3)]
        yield from route(e)

    def breakdown(res, dur, name):
        def body(e):
            yield from m.use(res, dur(), prio=-2)
            m.leave(e, "done")
        return body

    if det:
        m.every("job", lambda: 22.7, job)
        m.every("lathe_breakdown", lambda: 603.3, breakdown(lathe, lambda: 45.1, "l"))
        m.every("mill_breakdown", lambda: 481.7, breakdown(mill, lambda: 40.9, "m"))
        m.every("drill_breakdown", lambda: 723.1, breakdown(drill, lambda: 30.7, "d"))
    else:
        m.every("job", lambda: m.exp(22), job)
        m.every("lathe_breakdown", lambda: m.exp(600), breakdown(lathe, lambda: m.exp(45), "l"))
        m.every("mill_breakdown", lambda: m.exp(480), breakdown(mill, lambda: m.exp(40), "m"))
        m.every("drill_breakdown", lambda: m.exp(720), breakdown(drill, lambda: m.exp(30), "d"))
    return m.run()
