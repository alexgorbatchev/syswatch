"""Where the app's main thread spends an idle second, by stage.

    stages.py <out.stacks.txt> <thread> <ms-a-second>

<thread> is the main thread's number, which record.sh prints, and <ms-a-second>
what measure.py measured for it (1.4% of one core is 14). A sample counts for the
first stage below that its stack names. One that names none, because a library
without frame pointers cut the stack, counts for the file it is in: the GPU
driver, the C library and the clock among them.
"""

import sys
from collections import defaultdict

from stacks import file_of, samples

STAGES = [
    ("history push (grouping)", ("history::History>::push",)),
    ("recording push", ("recording::Recording>::push",)),
    ("monitor push, rest", ("monitor::Monitor>::push",)),
    ("present", ("Window>::present", "WgpuRenderer", "wgpu_renderer")),
    ("draw: layout", ("compute_layout", "request_layout")),
    ("draw: prepaint", ("prepaint",)),
    ("draw: paint", ("::paint", "paint_")),
    ("draw: scene", ("Scene>::finish",)),
    # The frame GPUI draws when a window asks for one, as 0.3.10 compiles it.
    ("draw: rest", ("{closure#10}::{closure#4}", "Window>::draw")),
    ("x11 events", ("process_x11_events",)),
    ("refresh timer, rest", ("start_refresh_loop",)),
    ("waiting for events", ("epoll_pwait", "calloop::sys::Poll>::poll", "EventLoop<()>>::dispatch")),
]

path, thread, scale = sys.argv[1], sys.argv[2], float(sys.argv[3])
spent = defaultdict(int)
for _, weight, frames in samples(path, thread):
    stack = " | ".join(frames)
    named = (stage for stage, needles in STAGES if any(needle in stack for needle in needles))
    spent[next(named, f"cut short in {file_of(frames[0])}")] += weight
total = sum(spent.values())
for stage, weight in sorted(spent.items(), key=lambda item: -item[1]):
    print(f"{weight / total:6.1%}  {weight / total * scale:5.2f} ms/s  {stage}")
