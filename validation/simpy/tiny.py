"""SimPy twin of validation/det/tiny_schedule.sim (deterministic only)."""
from wlkit import Model


def replicate(seed, det=True):
    m = Model(seed, None, 0.0, {"j": ()})
    r = m.resource("r", sched=[(0, 2), (10, 1), (25, 3)])

    def j(e):
        yield from m.use(r, 9)
        m.leave(e, "done")
    m.every("j", lambda: 3, j, first=0, limit=12)
    return m.run()
