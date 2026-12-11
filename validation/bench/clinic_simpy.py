"""Run the SimPy clinic twin for REPS replications: clinic_simpy.py REPS"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "simpy"))
import numpy as np  # noqa: E402

import clinic  # noqa: E402

reps = int(sys.argv[1])
arrivals = 0
for s in np.random.SeedSequence(1).spawn(reps):
    r = clinic.replicate(s)
    arrivals += r["walkin.arrived"] + r["ambulance.arrived"]
print("arrivals in measured window", arrivals)
