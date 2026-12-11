"""SimPy twin of examples/warehouse.sim (and validation/det/warehouse_det.sim). Runs until done."""
from math import floor

from wlkit import Model

LABELS = {"order": ("shipped",), "rush": ()}


def replicate(seed, det=False):
    m = Model(seed, None, 0.0, LABELS)
    picker = m.resource("picker", sched=[(0, 4), (90, 6)])
    packer = m.resource("packer", cap=3)
    dock = m.resource("dock", cap=4)
    env = m.env

    def order(e):
        if det:
            k = floor(env.now * 1.37) % 10
            lines = 1 + 2 * (k >= 5) + 5 * (k >= 8)
            bulky = k % 5 == 3
        else:
            lines = m.pick([(1, 5), (3, 3), (8, 2)])
            bulky = False
        yield from m.use(picker, lines * 1.3 if det else lines * m.uniform(1, 2))
        m.record("pick_done", env.now - e.t0)
        yield from m.use(packer, 2.1 + 0.5 * lines if det else m.uniform(1.5, 2.5) + 0.5 * lines)
        m.record("pack_done", env.now - e.t0)
        if not det:
            bulky = m.branch(0.2) == 0
        if bulky:
            yield from m.use(dock, 8.1 if det else m.uniform(6, 10), n=2)
        else:
            yield from m.use(dock, 2.3 if det else m.uniform(1, 3))
        m.record("ship_done", env.now - e.t0)
        m.leave(e, "shipped")

    def rush(e):
        yield from m.use(picker, 3.7 if det else m.exp(4), prio=-1)
        yield from m.use(packer, 2, prio=-1)
        yield from m.use(dock, 2, prio=-1)
        m.leave(e, "done")

    if det:
        m.every("order", lambda: 0.7, order, first=0, limit=300)
        m.every("rush", lambda: 25.3, rush, first=10.1, limit=10)
    else:
        m.every("order", lambda: 0.0, order, first=0, limit=300)
        m.every("rush", lambda: 25.0, rush, first=10, limit=10)
    return m.run()
