"""Samples of one thread, read from what record.sh writes."""

import re

# `name 1234 5678.123456:   144 cpu/cycles/P:`; a name may hold spaces.
HEADER = re.compile(r"^(.+?)\s+(\d+)\s+([\d.]+):\s+(\d+)\s")


def samples(path, thread):
    """Yield (seconds, weight, frames) of each sample of a thread.

    Frames come innermost first, each as `function (file)`, as perf prints it.
    """
    frames, at, weight, mine = [], 0.0, 0, False
    for line in open(path, errors="replace"):
        if not line.strip():
            if mine and frames:
                yield at, weight, frames
            frames, mine = [], False
        elif not line.startswith((" ", "\t")):
            found = HEADER.match(line)
            if found:
                mine = found.group(2) == thread
                at, weight = float(found.group(3)), int(found.group(4))
        else:
            parts = line.strip().split(" ", 1)
            frames.append(parts[1] if len(parts) > 1 else parts[0])
    if mine and frames:
        yield at, weight, frames


def short(frame):
    """A frame's function, without its file, offset and type arguments."""
    frame = re.sub(r" \([^()]*\)$", "", frame)
    frame = re.sub(r"\+0x[0-9a-f]+$", "", frame)
    for _ in range(2):
        frame = re.sub(r"<[^<>]*>", "<>", frame)
    return frame[:120]


def file_of(frame):
    """The program or library a frame is in."""
    found = re.search(r"\(([^()]*)\)$", frame)
    return found.group(1).rsplit("/", 1)[-1] if found else "?"
