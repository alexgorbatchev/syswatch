"""The functions a thread's time is spent in themselves, not in what they call.

    functions.py <out.stacks.txt> <thread> <ms-a-second> [under] [without ...]

Counts only samples whose stack names [under], and none of [without ...]. An
empty [under] counts all: `functions.py out 1234 14 "" start_refresh_loop`
tells what the main thread does outside the refresh timer.
"""

import sys
from collections import defaultdict

from stacks import samples, short

path, thread, scale = sys.argv[1], sys.argv[2], float(sys.argv[3])
under = sys.argv[4] if len(sys.argv) > 4 else ""
without = sys.argv[5:]

spent = defaultdict(int)
total = selected = 0
for _, weight, frames in samples(path, thread):
    total += weight
    stack = " | ".join(frames)
    if under in stack and not any(name in stack for name in without):
        selected += weight
        spent[short(frames[0])] += weight

print(f"selected: {selected / total * scale:.2f} ms/s of {scale} ms/s")
for function, weight in sorted(spent.items(), key=lambda item: -item[1])[:45]:
    print(f"  {weight / total * scale:5.2f} ms/s  {function}")
