"""The call tree under one function, with each call's share of it.

    tree.py <out.stacks.txt> <thread> <function> [depth] [least-percent]

<function> is part of a name, such as `Collector>::sample_at`. Calls deeper
than [depth] (6) or with less than [least-percent] (1.5) of the function's time
are left out.
"""

import sys
from collections import defaultdict

from stacks import samples, short

path, thread, root = sys.argv[1], sys.argv[2], sys.argv[3]
depth = int(sys.argv[4]) if len(sys.argv) > 4 else 6
least = float(sys.argv[5]) if len(sys.argv) > 5 else 1.5

calls = defaultdict(int)
total = under = 0
for _, weight, frames in samples(path, thread):
    total += weight
    outermost_first = frames[::-1]
    at = next((i for i, frame in enumerate(outermost_first) if root in frame), None)
    if at is None:
        continue
    under += weight
    below = outermost_first[at + 1 :]
    for cut in range(1, min(depth, len(below)) + 1):
        calls[tuple(below[:cut])] += weight

if not under:
    sys.exit(f"no sample of thread {thread} is under '{root}'")
print(f"under '{root}': {under / total:.1%} of the thread's samples")
for call in sorted(calls, key=lambda call: (call[:-1], -calls[call])):
    share = calls[call] / under
    if share * 100 >= least:
        print(f"{'  ' * (len(call) - 1)}{share:6.1%}  {short(call[-1])}")
