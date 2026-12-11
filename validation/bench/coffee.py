"""examples/coffee.sim in plain SimPy, one replication (stdlib random only)."""
import random

import simpy

rnd = random.Random(1)
env = simpy.Environment()
barista = simpy.Resource(env, 1)
tis = []


def customer():
    t0 = env.now
    with barista.request() as req:
        yield req
        yield env.timeout(rnd.triangular(1, 3, 1.5))
    tis.append(env.now - t0)


def arrivals():
    while True:
        yield env.timeout(rnd.expovariate(0.5))
        env.process(customer())


env.process(arrivals())
env.run(until=480)
print(len(tis), sum(tis) / len(tis))
