"""How a thread's time divides between redraws and what happens between them.

    bursts.py <out.stacks.txt> <thread>

Samples less than 4 ms apart are one burst of work. One that lasts 3 ms or more
is a redraw; the short ones are the refresh timer and events.
"""

import sys

from stacks import samples

path, thread = sys.argv[1], sys.argv[2]
taken = sorted((at, weight) for at, weight, _ in samples(path, thread))
if not taken:
    sys.exit(f"no sample of thread {thread}")

bursts = []
start = last = taken[0][0]
weight = 0
for at, of_sample in taken:
    if at - last > 0.004:
        bursts.append((last - start, weight))
        start, weight = at, 0
    last = at
    weight += of_sample
bursts.append((last - start, weight))

span = taken[-1][0] - taken[0][0]
total = sum(weight for _, weight in bursts)
print(f"{len(taken)} samples over {span:.1f} s in {len(bursts)} bursts")
for name, group in (
    ("redraws", [burst for burst in bursts if burst[0] >= 0.003]),
    ("between them", [burst for burst in bursts if burst[0] < 0.003]),
):
    share = sum(weight for _, weight in group) / total
    print(f"{name}: {len(group) / span:.2f} a second, {share:.1%} of the thread's time")
