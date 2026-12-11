"""SimPy twin of examples/clinic.sim (and validation/det/clinic_det.sim)."""
from math import floor

from wlkit import Model

SEEN = ("admitted", "discharged", "lwbs")
LABELS = {"walkin": ("balked",) + SEEN, "ambulance": SEEN}
LENGTH, WARMUP = 4320.0, 1440.0


def replicate(seed, det=False):
    m = Model(seed, LENGTH, WARMUP, LABELS)
    nurse = m.resource("nurse", cap=1)
    doctor = m.resource("doctor", sched=[(0, 2), (480, 4), (960, 3)], repeat=1440)
    env = m.env

    def see_doctor(e):
        a = e["acuity"]
        if a == 1:
            yield from m.seize(doctor, 2, prio=1)
            m.record("wait_critical", env.now - e.t0)
            yield env.timeout(35.3 if det else m.lognormal(35, 15))
            doctor.release(2)
            m.leave(e, "admitted")
        elif a == 2:
            yield from m.seize(doctor, 1, prio=2)
            m.record("wait_urgent", env.now - e.t0)
            yield env.timeout(25.1 if det else m.exp(25))
            doctor.release(1)
            if (e["k"] % 5 == 0) if det else (m.branch(0.2) == 0):
                m.leave(e, "admitted")
            else:
                m.leave(e, "discharged")
        else:
            ok = yield from m.seize(doctor, 1, prio=3, maxwait=61.3 if det else m.exp(90))
            if not ok:
                m.leave(e, "lwbs")
                return
            m.record("wait_minor", env.now - e.t0)
            yield env.timeout(15.7 if det else m.gamma(2, 7.5))
            doctor.release(1)
            m.leave(e, "discharged")

    def walkin(e):
        e["k"] = floor(env.now * 1.37) % 10  # only used by the deterministic variant
        if nurse.queue() >= 6:
            m.leave(e, "balked")
            return
        yield from m.use(nurse, 8.3 if det else m.tri(2, 4, 8))
        if det:
            k = e["k"]
            e["acuity"] = 1 if k == 0 else 2 if k < 4 else 3
        else:
            e["acuity"] = (1, 2, 3)[m.branch(0.1, 0.3)]
        yield from see_doctor(e)

    def ambulance(e):
        e["k"] = floor(env.now * 1.37) % 10
        e["acuity"] = 1
        yield from see_doctor(e)

    if det:
        # gap 12 min before 08:00, 7.7 until 20:00, 15 after, like the rate table
        def gap():
            h = env.now % 1440
            return 12 - 4.3 * (h >= 480) + 7.3 * (h >= 1200)
        m.every("walkin", gap, walkin)
        m.every("ambulance", lambda: 130.7, ambulance)
    else:
        table = [(0, 3 / 60), (480, 7 / 60), (1200, 4 / 60)]
        m.rate("walkin", table, 1440, walkin)
        m.every("ambulance", lambda: m.exp(120), ambulance)
    return m.run()
