"""M/M/1 at utilization 0.9 in plain SimPy (simpy.Resource, stdlib random only).
usage: mm1.py REPS LENGTH [seed]   prints arrivals and mean wait."""
import random
import sys

import simpy


def replicate(seed, length):
    rnd = random.Random(seed)
    env = simpy.Environment()
    server = simpy.Resource(env, 1)
    n = [0, 0.0, 0]  # arrivals, total wait, served

    def customer():
        t0 = env.now
        with server.request() as req:
            yield req
            n[1] += env.now - t0
            n[2] += 1
            yield env.timeout(rnd.expovariate(1.0))

    def arrivals():
        while True:
            yield env.timeout(rnd.expovariate(0.9))
            n[0] += 1
            env.process(customer())

    env.process(arrivals())
    env.run(until=length)
    return n


if __name__ == "__main__":
    reps, length = int(sys.argv[1]), float(sys.argv[2])
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    tot = [0, 0.0, 0]
    for r in range(reps):
        a = replicate(seed * 100003 + r, length)
        tot = [x + y for x, y in zip(tot, a)]
    print(f"arrivals {tot[0]} mean_wait {tot[1] / tot[2]:.4f}")
