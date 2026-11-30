"""What drawing a frame costs, by view and by what the stack names.

    views.py <out.stacks.txt> <thread> <ms-a-second>

Counts samples under the frame GPUI draws for a window. The second list counts
a sample for every name its stack holds, so its lines overlap.
"""

import sys
from collections import defaultdict

from stacks import samples

# As GPUI 0.3.10 compiles the frame a window asks for.
FRAME = "{closure#10}::{closure#4}"
VIEWS = [
    ("processes", "window::processes::Processes"),
    ("cards and pages", "window::dashboard::Dashboard"),
    ("all hosts", "window::fleet::Fleet"),
]
NAMES = [
    "Window>::present",
    "prepaint",
    "request_layout",
    "compute_layout",
    "taffy::",
    "layout_line",
    "shape_line",
    "TextSystem",
    "paint_path",
    "Scene>::finish",
    "Processes>::refresh",
    "ProcessTable>::navigable",
    "process_tree::Forest",
    "ForestCache",
    "Processes as gpui::element::Render>::render",
    "Dashboard as gpui::element::Render>::render",
    "MainWindow as gpui::element::Render>::render",
    "column_tree::ColumnTree",
    "uniform_list",
    "components::chart",
    "window::toolbar",
    "window::details",
    "panels::",
]

path, thread, scale = sys.argv[1], sys.argv[2], float(sys.argv[3])
by_view, by_name = defaultdict(int), defaultdict(int)
total = drawn = 0
for _, weight, frames in samples(path, thread):
    total += weight
    stack = " | ".join(frames)
    if FRAME not in stack:
        continue
    drawn += weight
    view = next((view for view, needle in VIEWS if needle in stack), "the window itself")
    by_view[view] += weight
    for name in NAMES:
        if name in stack:
            by_name[name] += weight

print(f"drawing: {drawn / total * scale:.2f} ms/s of {scale} ms/s")
for view, weight in sorted(by_view.items(), key=lambda item: -item[1]):
    print(f"  {weight / total * scale:5.2f} ms/s  {view}")
print("by name, overlapping:")
for name, weight in sorted(by_name.items(), key=lambda item: -item[1]):
    print(f"  {weight / total * scale:5.2f} ms/s  {name}")
