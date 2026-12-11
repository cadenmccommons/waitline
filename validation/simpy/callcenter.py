"""SimPy twin of examples/callcenter.sim (and validation/det/callcenter_det.sim)."""
from math import floor

from wlkit import Model

LABELS = {
    "call": ("busy_signal", "resolved", "abandoned", "gave_up_on_specialist"),
    "callback": (),
}
LENGTH, WARMUP = 4320.0, 1440.0


def replicate(seed, det=False):
    m = Model(seed, LENGTH, WARMUP, LABELS)
    agent = m.resource("agent", sched=[(0, 2), (360, 4), (540, 9), (780, 6), (1020, 7), (1260, 2)], repeat=1440)
    spec = m.resource("specialist", cap=2)
    env = m.env

    def call(e):
        if agent.queue() >= 8:
            m.leave(e, "busy_signal")
            return
        k = floor(env.now * 1.37) % 10  # deterministic variant only
        if det:
            e["vip"] = 1 if k == 0 else 0
        else:
            e["vip"] = 1 if m.branch(0.1) == 0 else 0
        v = e["vip"]
        patience = 3.1 + 4.9 * v if det else m.exp(3 + 5 * v)
        ok = yield from m.seize(agent, 1, prio=-v, maxwait=patience)
        if not ok:
            m.leave(e, "abandoned")
            return
        m.record("speed_of_answer", env.now - e.t0)
        yield env.timeout(6.3 if det else m.lognormal(5, 3))
        agent.release(1)
        if (k % 5 == 1) if det else (m.branch(0.2) == 0):
            ok = yield from m.use(spec, 8.2 if det else m.exp(8), maxwait=10)
            if not ok:
                m.leave(e, "gave_up_on_specialist")
                return
        m.leave(e, "resolved")

    def callback(e):
        yield from m.use(agent, 4.1 if det else m.tri(2, 4, 9), prio=5)
        m.leave(e, "done")

    if det:
        def gap():  # 60 / rate, rate follows the table
            h = env.now % 1440
            return 60 / (15 + 25 * (h >= 360) + 50 * (h >= 540) - 30 * (h >= 780) + 15 * (h >= 1020) - 55 * (h >= 1260))
        m.every("call", gap, call)
        m.every("callback", lambda: 24.9, callback)
    else:
        table = [(0, 15 / 60), (360, 40 / 60), (540, 90 / 60), (780, 60 / 60), (1020, 75 / 60), (1260, 20 / 60)]
        m.rate("call", table, 1440, call)
        m.every("callback", lambda: m.exp(25), callback)
    return m.run()
