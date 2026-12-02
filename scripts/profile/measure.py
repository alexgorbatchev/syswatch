#!/usr/bin/env python3
"""Cross-platform (Linux/macOS) process CPU and memory measurement and CI gate.

Source: ai-registry cpu-mem-debugging/scripts/measure.py
Dependencies: Python 3.9+ standard library only (standalone, copy-ready for CI).

Exit codes:
  0  Measurement succeeded and all configured budget gates passed.
  1  Measurement succeeded and one or more budget gates failed.
  2  Invalid arguments, unsupported platform/option, crash, readiness failure,
     or unreadable OS metrics.
"""

from __future__ import annotations

import argparse
import collections
import contextlib
import dataclasses
import fcntl
import json
import os
import platform
import pty
import re
import select
import shlex
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
from pathlib import Path
from typing import Any

SCRIPT_VERSION = "1.0.0"

SIZE_UNITS_DECIMAL: dict[str, int] = {
    "b": 1,
    "kb": 1_000,
    "mb": 1_000_000,
    "gb": 1_000_000_000,
    "tb": 1_000_000_000_000,
}

SIZE_UNITS_BINARY: dict[str, int] = {
    "k": 1024,
    "ki": 1024,
    "kib": 1024,
    "m": 1024**2,
    "mi": 1024**2,
    "mib": 1024**2,
    "g": 1024**3,
    "gi": 1024**3,
    "gib": 1024**3,
    "t": 1024**4,
    "ti": 1024**4,
    "tib": 1024**4,
}

SIZE_PATTERN = re.compile(r"^\s*([0-9]+(?:\.[0-9]+)?)\s*([a-zA-Z]*)\s*$")

LINUX_GPU_MARKERS = (
    "libvulkan",
    "vulkan",
    "nvidia",
    "nvidiactl",
    "libgl",
    "libegl",
    "libgallium",
    "mesa",
    "libdrm",
    "/dri/",
    "radeon",
    "amdgpu",
    "intel_icd",
    "swrast",
    "llvmpipe",
    "lavapipe",
    "nouveau",
)


class MeasurementError(RuntimeError):
    """Raised when measurement cannot complete (maps to exit code 2)."""


class _SignalTerminate(SystemExit):
    """Raised on SIGINT/SIGTERM so finally blocks always clean up."""


@dataclasses.dataclass
class ProcStat:
    pid: int
    comm: str
    state: str
    ppid: int
    utime: int
    stime: int
    cutime: int
    cstime: int
    num_threads: int
    rss_pages: int


@dataclasses.dataclass
class MemorySnapshot:
    rss_bytes: int
    pss_bytes: int | None = None
    private_dirty_bytes: int | None = None
    swap_bytes: int | None = None
    footprint_bytes: int | None = None
    footprint_peak_bytes: int | None = None


@dataclasses.dataclass
class ThreadCPU:
    tid: int
    name: str
    user_pct: float | None
    system_pct: float | None
    total_pct: float
    pid: int | None = None

    def to_dict(self) -> dict[str, Any]:
        out: dict[str, Any] = {
            "tid": self.tid,
            "name": self.name,
            "user_pct": round(self.user_pct, 3) if self.user_pct is not None else None,
            "system_pct": round(self.system_pct, 3)
            if self.system_pct is not None
            else None,
            "total_pct": round(self.total_pct, 3),
        }
        if self.pid is not None:
            out["pid"] = self.pid
        return out


@dataclasses.dataclass
class MappingEntry:
    name: str
    category: str
    rss_bytes: int
    pss_bytes: int | None = None
    private_dirty_bytes: int | None = None

    def to_dict(self) -> dict[str, Any]:
        out: dict[str, Any] = {
            "name": self.name,
            "category": self.category,
            "rss_bytes": self.rss_bytes,
        }
        if self.pss_bytes is not None:
            out["pss_bytes"] = self.pss_bytes
        if self.private_dirty_bytes is not None:
            out["private_dirty_bytes"] = self.private_dirty_bytes
        return out


@dataclasses.dataclass
class MemMapSummary:
    categories: dict[str, dict[str, int]]
    top_mappings: list[MappingEntry]

    def to_dict(self, top_n: int = 15) -> dict[str, Any]:
        return {
            "categories": self.categories,
            "top_mappings": [m.to_dict() for m in self.top_mappings[:top_n]],
        }


@dataclasses.dataclass
class GateConfig:
    max_rss_bytes: int | None = None
    max_pss_bytes: int | None = None
    max_footprint_bytes: int | None = None
    max_cpu_pct: float | None = None
    max_growth_bytes: int | None = None


@dataclasses.dataclass
class MeasureConfig:
    command: list[str] = dataclasses.field(default_factory=list)
    pid: int | None = None
    mode: str = "plain"
    cols: int = 160
    rows: int = 55
    screen: str = "1600x1000x24"
    display: int | None = None
    isolate_env: bool = False
    isolate_home: bool = False
    cwd: str | None = None
    env: list[str] = dataclasses.field(default_factory=list)
    unset_env: list[str] = dataclasses.field(default_factory=list)
    ready_cmd: str | None = None
    ready_window: str | None = None
    ready_timeout: float = 30.0
    warmup: float = 5.0
    duration: float = 10.0
    interval: float = 1.0
    include_children: bool = False
    memmap: bool = False
    top_maps: int = 15
    top_threads: int = 15
    log_file: str | None = None
    gates: GateConfig = dataclasses.field(default_factory=GateConfig)


def parse_size_bytes(raw: str) -> int:
    """Parse a byte size like '100MB', '100MiB', '1.5GB', or '100000000'."""
    match = SIZE_PATTERN.match(raw)
    if not match:
        raise ValueError(f"invalid byte size: {raw!r}")
    value = float(match.group(1))
    unit = match.group(2).lower()
    if not unit:
        return round(value)
    if unit in SIZE_UNITS_DECIMAL:
        return round(value * SIZE_UNITS_DECIMAL[unit])
    if unit in SIZE_UNITS_BINARY:
        return round(value * SIZE_UNITS_BINARY[unit])
    raise ValueError(f"unknown size unit {unit!r} in {raw!r}")


def parse_binary_size_bytes(raw: str) -> int:
    """Parse macOS vmmap/footprint binary sizes like '142.3M', '512K', '0K'."""
    match = SIZE_PATTERN.match(raw)
    if not match:
        raise ValueError(f"invalid binary size: {raw!r}")
    value = float(match.group(1))
    unit = match.group(2).lower()
    if not unit or unit == "b":
        return round(value)
    if unit in SIZE_UNITS_BINARY:
        return round(value * SIZE_UNITS_BINARY[unit])
    if unit in SIZE_UNITS_DECIMAL:
        return round(value * SIZE_UNITS_DECIMAL[unit])
    raise ValueError(f"unknown size unit {unit!r} in {raw!r}")


def format_bytes(num_bytes: float) -> str:
    """Format byte counts showing decimal MB and binary MiB."""
    sign = "-" if num_bytes < 0 else ""
    abs_bytes = abs(float(num_bytes))
    if abs_bytes < 1024:
        return f"{sign}{round(abs_bytes)} B"
    if abs_bytes < 1_000_000:
        return f"{sign}{abs_bytes / 1024:.1f} KiB"
    return (
        f"{sign}{abs_bytes / 1_000_000:.2f} MB ({sign}{abs_bytes / 1_048_576:.2f} MiB)"
    )


def parse_proc_stat(text: str) -> ProcStat:
    """Parse a Linux /proc/<pid>/stat or /proc/<pid>/task/<tid>/stat line."""
    lparen = text.find("(")
    rparen = text.rfind(")")
    if lparen == -1 or rparen == -1 or rparen <= lparen:
        raise ValueError(f"malformed /proc stat line: {text!r}")
    pid = int(text[:lparen].strip())
    comm = text[lparen + 1 : rparen]
    rest = text[rparen + 2 :].split()
    if len(rest) < 22:
        raise ValueError(f"too few fields in /proc stat line: {len(rest)}")
    return ProcStat(
        pid=pid,
        comm=comm,
        state=rest[0],
        ppid=int(rest[1]),
        utime=int(rest[11]),
        stime=int(rest[12]),
        cutime=int(rest[13]),
        cstime=int(rest[14]),
        num_threads=int(rest[17]),
        rss_pages=int(rest[21]),
    )


def parse_smaps_rollup(text: str) -> MemorySnapshot:
    """Parse Linux /proc/<pid>/smaps_rollup."""
    values: dict[str, int] = {}
    for line in text.splitlines():
        if ":" not in line:
            continue
        key, rest = line.split(":", 1)
        parts = rest.strip().split()
        if not parts:
            continue
        if parts[0].isdigit():
            mult = 1024 if len(parts) > 1 and parts[1].lower() == "kb" else 1
            values[key.strip()] = int(parts[0]) * mult
    if "Rss" not in values:
        raise ValueError("Rss field missing from smaps_rollup")
    return MemorySnapshot(
        rss_bytes=values["Rss"],
        pss_bytes=values.get("Pss"),
        private_dirty_bytes=values.get("Private_Dirty"),
        swap_bytes=values.get("Swap"),
    )


def parse_proc_status_memory(text: str) -> MemorySnapshot:
    """Fallback Linux memory parser using /proc/<pid>/status."""
    values: dict[str, int] = {}
    for line in text.splitlines():
        if ":" not in line:
            continue
        key, rest = line.split(":", 1)
        key = key.strip()
        if key not in ("VmRSS", "VmSwap"):
            continue
        parts = rest.strip().split()
        if parts and parts[0].isdigit():
            mult = 1024 if len(parts) > 1 and parts[1].lower() == "kb" else 1
            values[key] = int(parts[0]) * mult
    if "VmRSS" not in values:
        raise ValueError("VmRSS field missing from /proc status")
    return MemorySnapshot(
        rss_bytes=values["VmRSS"],
        pss_bytes=None,
        private_dirty_bytes=None,
        swap_bytes=values.get("VmSwap"),
    )


def parse_proc_status_switches(text: str) -> tuple[int, int]:
    """Parse voluntary and nonvoluntary context switches from /proc/.../status."""
    voluntary = 0
    nonvoluntary = 0
    for line in text.splitlines():
        if line.startswith("voluntary_ctxt_switches:"):
            voluntary = int(line.split(":", 1)[1].strip())
        elif line.startswith("nonvoluntary_ctxt_switches:"):
            nonvoluntary = int(line.split(":", 1)[1].strip())
    return voluntary, nonvoluntary


def _is_linux_gpu_mapping(raw_name: str, has_gpu_context: bool) -> bool:
    lower = raw_name.lower()
    if any(marker in lower for marker in LINUX_GPU_MARKERS):
        return True
    return bool(has_gpu_context and "libllvm" in lower)


def classify_linux_mapping(
    raw_name: str, exe_path: str | None = None, has_gpu_context: bool = False
) -> str:
    """Classify a Linux /proc/<pid>/smaps mapping into a high-level category."""
    name = raw_name.strip()
    if not name or name.startswith(("anon_inode:", "/memfd:")):
        if _is_linux_gpu_mapping(name, has_gpu_context):
            return "graphics"
        return "anonymous"
    if name == "[heap]":
        return "heap"
    if name == "[stack]" or name.startswith("[stack:"):
        return "stack"
    if name.startswith("[") and name.endswith("]"):
        return "other"
    if _is_linux_gpu_mapping(name, has_gpu_context):
        return "graphics"
    cleaned = name[:-10].strip() if name.endswith(" (deleted)") else name
    if exe_path:
        exe_clean = (
            exe_path[:-10].strip() if exe_path.endswith(" (deleted)") else exe_path
        )
        if cleaned == exe_clean:
            return "binary"
    if ".so" in os.path.basename(cleaned):
        return "shared_libs"
    if cleaned.startswith("/dev/"):
        return "other"
    return "files"


SMAPS_HEADER_RE = re.compile(
    r"^[0-9a-fA-F]+-[0-9a-fA-F]+\s+[rwxps-]{4}\s+[0-9a-fA-F]+\s+"
)


def parse_smaps(text: str, exe_path: str | None = None) -> MemMapSummary:
    """Parse Linux /proc/<pid>/smaps into category totals and top mappings."""
    entries: list[tuple[str, int, int, int]] = []
    current_name: str | None = None
    cur_rss = cur_pss = cur_pdirty = 0

    def flush() -> None:
        nonlocal current_name, cur_rss, cur_pss, cur_pdirty
        if current_name is not None and (cur_rss or cur_pss or cur_pdirty):
            entries.append((current_name, cur_rss, cur_pss, cur_pdirty))
        cur_rss = cur_pss = cur_pdirty = 0

    for line in text.splitlines():
        if SMAPS_HEADER_RE.match(line):
            flush()
            parts = line.split(None, 5)
            current_name = parts[5].strip() if len(parts) >= 6 else ""
            continue
        if current_name is None or ":" not in line:
            continue
        key, rest = line.split(":", 1)
        if key not in ("Rss", "Pss", "Private_Dirty"):
            continue
        parts = rest.strip().split()
        if not parts or not parts[0].isdigit():
            continue
        val = int(parts[0]) * (
            1024 if len(parts) > 1 and parts[1].lower() == "kb" else 1
        )
        if key == "Rss":
            cur_rss += val
        elif key == "Pss":
            cur_pss += val
        elif key == "Private_Dirty":
            cur_pdirty += val
    flush()

    has_gpu_context = any(
        any(marker in name.lower() for marker in LINUX_GPU_MARKERS)
        for name, _, _, _ in entries
    )

    by_label: dict[tuple[str, str], list[int]] = {}
    categories: dict[str, dict[str, int]] = {}
    for raw_name, rss, pss, pdirty in entries:
        category = classify_linux_mapping(
            raw_name, exe_path=exe_path, has_gpu_context=has_gpu_context
        )
        if not raw_name:
            label = "[anonymous]"
        elif raw_name.startswith("[") and raw_name.endswith("]"):
            label = raw_name
        else:
            cleaned = (
                raw_name[:-10].strip() if raw_name.endswith(" (deleted)") else raw_name
            )
            label = os.path.basename(cleaned) or cleaned
        bucket = by_label.setdefault((label, category), [0, 0, 0])
        bucket[0] += rss
        bucket[1] += pss
        bucket[2] += pdirty

        cat = categories.setdefault(
            category, {"rss_bytes": 0, "pss_bytes": 0, "private_dirty_bytes": 0}
        )
        cat["rss_bytes"] += rss
        cat["pss_bytes"] += pss
        cat["private_dirty_bytes"] += pdirty

    top_mappings = [
        MappingEntry(
            name=label,
            category=category,
            rss_bytes=vals[0],
            pss_bytes=vals[1],
            private_dirty_bytes=vals[2],
        )
        for (label, category), vals in by_label.items()
    ]
    top_mappings.sort(key=lambda item: (-item.rss_bytes, item.name))
    return MemMapSummary(categories=categories, top_mappings=top_mappings)


def parse_ps_time_seconds(raw: str) -> float:
    """Parse BSD/POSIX ps TIME formats: '0:01.23', '12:34', '1:02:03.45', '2-01:02:03'."""
    token = raw.strip()
    days = 0
    if "-" in token:
        day_part, token = token.split("-", 1)
        days = int(day_part)
    parts = token.split(":")
    if len(parts) == 2:
        hours = 0
        minutes = int(parts[0])
        seconds = float(parts[1])
    elif len(parts) == 3:
        hours = int(parts[0])
        minutes = int(parts[1])
        seconds = float(parts[2])
    else:
        raise ValueError(f"unrecognized ps TIME format: {raw!r}")
    return days * 86400 + hours * 3600 + minutes * 60 + seconds


def parse_macos_ps_processes(text: str) -> dict[int, tuple[int, int]]:
    """Parse `ps -axo pid=,ppid=,rss=` output -> {pid: (ppid, rss_bytes)}."""
    procs: dict[int, tuple[int, int]] = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 3:
            continue
        try:
            pid = int(parts[0])
            ppid = int(parts[1])
            rss_kib = int(parts[2])
        except ValueError:
            continue
        procs[pid] = (ppid, rss_kib * 1024)
    return procs


@dataclasses.dataclass
class MacThreadRow:
    index: int
    cpu_pct: float
    cpu_seconds: float


def parse_macos_ps_threads(text: str) -> list[MacThreadRow]:
    """Parse macOS `ps -M -p <pid> -o %cpu=,time=` output into per-thread CPU rows."""
    rows: list[MacThreadRow] = []
    for idx, line in enumerate(text.splitlines()):
        parts = line.split()
        if len(parts) < 2:
            continue
        try:
            cpu_pct = float(parts[0])
            cpu_sec = parse_ps_time_seconds(parts[1])
        except ValueError:
            continue
        rows.append(MacThreadRow(index=idx, cpu_pct=cpu_pct, cpu_seconds=cpu_sec))
    return rows


def parse_macos_ps_time(text: str) -> float | None:
    """Parse macOS `ps -p <pid> -o time=` single-process cumulative CPU seconds."""
    for line in text.splitlines():
        token = line.strip()
        if not token:
            continue
        try:
            return parse_ps_time_seconds(token)
        except ValueError:
            continue
    return None


def classify_macos_region(region_type: str) -> str:
    """Map macOS vmmap REGION TYPE names into unified categories."""
    upper = region_type.upper()
    if upper.startswith("MALLOC") or "HEAP" in upper or "WEBMALLOC" in upper:
        return "heap"
    if "STACK" in upper:
        return "stack"
    if any(
        token in upper
        for token in (
            "IOACCELERATOR",
            "IOSURFACE",
            "CG IMAGE",
            "CG RASTER",
            "COREANIMATION",
            "METAL",
            "OPENGL",
            "GPU",
            "IMAGE IO",
        )
    ):
        return "graphics"
    if upper in (
        "__TEXT",
        "__DATA",
        "__DATA_CONST",
        "__DATA_DIRTY",
        "__LINKEDIT",
        "__OBJC_CONST",
    ):
        return "shared_libs"
    if "MAPPED FILE" in upper or "DYLD" in upper or "SHARED" in upper:
        return "files"
    if "VM_ALLOCATE" in upper or "JS JIT" in upper or "ANON" in upper:
        return "anonymous"
    return "other"


VMMAP_FOOTPRINT_RE = re.compile(
    r"^Physical footprint:\s+([0-9.]+\s*[a-zA-Z]*)\s*$", re.MULTILINE
)
VMMAP_FOOTPRINT_PEAK_RE = re.compile(
    r"^Physical footprint \(peak\):\s+([0-9.]+\s*[a-zA-Z]*)\s*$", re.MULTILINE
)


def parse_macos_vmmap_summary(
    text: str,
) -> tuple[int | None, int | None, MemMapSummary]:
    """Parse `vmmap --summary <pid>` into (footprint_bytes, peak_bytes, MemMapSummary)."""
    fp_match = VMMAP_FOOTPRINT_RE.search(text)
    fp_peak_match = VMMAP_FOOTPRINT_PEAK_RE.search(text)
    footprint = parse_binary_size_bytes(fp_match.group(1)) if fp_match else None
    footprint_peak = (
        parse_binary_size_bytes(fp_peak_match.group(1)) if fp_peak_match else None
    )

    lines = text.splitlines()
    header_idx: int | None = None
    col_names: list[str] = []
    for i, line in enumerate(lines):
        if "REGION TYPE" not in line:
            continue
        if "RESIDENT" in line:
            header_idx = i
            after = line.split("REGION TYPE", 1)[1].strip()
            # Collapse two-word single-line headers like "VIRTUAL SIZE", "RESIDENT SIZE", "DIRTY SIZE"
            raw_cols = re.split(r"\s{2,}", after)
            col_names = [c.strip().split()[0].upper() for c in raw_cols if c.strip()]
            break
        if i > 0 and "RESIDENT" in lines[i - 1]:
            header_idx = i
            col_names = [c.upper() for c in lines[i - 1].strip().split()]
            break

    categories: dict[str, dict[str, int]] = {}
    mappings: list[MappingEntry] = []

    if header_idx is not None:
        # Find separator line ("===..." or "---...")
        start = header_idx + 1
        while start < len(lines) and not (
            "===" in lines[start] or "---" in lines[start]
        ):
            start += 1
        start += 1
        res_pos = col_names.index("RESIDENT") if "RESIDENT" in col_names else 1
        dirty_pos = col_names.index("DIRTY") if "DIRTY" in col_names else 2
        num_cols = len(col_names) if col_names else 8

        for line in lines[start:]:
            stripped = line.strip()
            if not stripped or stripped.startswith(("===", "---")):
                if mappings:
                    break
                continue
            if stripped.startswith("TOTAL"):
                break
            tokens = stripped.split()
            if len(tokens) < num_cols + 1:
                continue
            metric_tokens = tokens[-num_cols:]
            region_name = " ".join(tokens[:-num_cols])
            try:
                res_bytes = parse_binary_size_bytes(metric_tokens[res_pos])
                dirty_bytes = parse_binary_size_bytes(metric_tokens[dirty_pos])
            except (ValueError, IndexError):
                continue
            if res_bytes == 0 and dirty_bytes == 0:
                continue
            category = classify_macos_region(region_name)
            cat = categories.setdefault(
                category, {"rss_bytes": 0, "private_dirty_bytes": 0}
            )
            cat["rss_bytes"] += res_bytes
            cat["private_dirty_bytes"] += dirty_bytes
            mappings.append(
                MappingEntry(
                    name=region_name,
                    category=category,
                    rss_bytes=res_bytes,
                    private_dirty_bytes=dirty_bytes,
                )
            )

    mappings.sort(key=lambda item: (-item.rss_bytes, item.name))
    return (
        footprint,
        footprint_peak,
        MemMapSummary(categories=categories, top_mappings=mappings),
    )


class LinuxProbe:
    """Read-only Linux /proc process probe."""

    def __init__(self, proc_root: str = "/proc") -> None:
        self.proc_root = Path(proc_root)
        self.clk_tck = int(os.sysconf("SC_CLK_TCK"))
        self.page_size = int(os.sysconf("SC_PAGE_SIZE"))

    def is_alive(self, pid: int) -> bool:
        stat_path = self.proc_root / str(pid) / "stat"
        try:
            stat = parse_proc_stat(
                stat_path.read_text(encoding="utf-8", errors="replace")
            )
        except (OSError, ValueError):
            return False
        return stat.state != "Z"

    def list_descendants(self, root_pid: int) -> list[int]:
        children_by_ppid: dict[int, list[int]] = collections.defaultdict(list)
        try:
            entries = list(self.proc_root.iterdir())
        except OSError:
            return []
        for entry in entries:
            if not entry.name.isdigit():
                continue
            pid = int(entry.name)
            try:
                stat = parse_proc_stat(
                    (entry / "stat").read_text(encoding="utf-8", errors="replace")
                )
            except (OSError, ValueError):
                continue
            children_by_ppid[stat.ppid].append(pid)
        result: list[int] = []
        queue = collections.deque(children_by_ppid.get(root_pid, []))
        seen = {root_pid}
        while queue:
            pid = queue.popleft()
            if pid in seen:
                continue
            seen.add(pid)
            result.append(pid)
            queue.extend(children_by_ppid.get(pid, []))
        return result

    def read_stat(self, pid: int) -> ProcStat:
        path = self.proc_root / str(pid) / "stat"
        try:
            return parse_proc_stat(path.read_text(encoding="utf-8", errors="replace"))
        except OSError as exc:
            raise MeasurementError(f"cannot read {path}: {exc}") from exc

    def read_threads(self, pid: int) -> dict[int, ProcStat]:
        task_dir = self.proc_root / str(pid) / "task"
        threads: dict[int, ProcStat] = {}
        try:
            entries = list(task_dir.iterdir())
        except OSError:
            return threads
        for entry in entries:
            if not entry.name.isdigit():
                continue
            try:
                st = parse_proc_stat(
                    (entry / "stat").read_text(encoding="utf-8", errors="replace")
                )
                threads[int(entry.name)] = st
            except (OSError, ValueError):
                continue
        return threads

    def read_thread_switches(self, pid: int) -> dict[int, tuple[int, int]]:
        task_dir = self.proc_root / str(pid) / "task"
        switches: dict[int, tuple[int, int]] = {}
        try:
            entries = list(task_dir.iterdir())
        except OSError:
            return switches
        for entry in entries:
            if not entry.name.isdigit():
                continue
            try:
                switches[int(entry.name)] = parse_proc_status_switches(
                    (entry / "status").read_text(encoding="utf-8", errors="replace")
                )
            except (OSError, ValueError):
                continue
        return switches

    def read_switches(self, pid: int) -> tuple[int, int]:
        vol = nonvol = 0
        for v, nv in self.read_thread_switches(pid).values():
            vol += v
            nonvol += nv
        return vol, nonvol

    def read_memory(self, pid: int) -> MemorySnapshot:
        rollup = self.proc_root / str(pid) / "smaps_rollup"
        try:
            return parse_smaps_rollup(
                rollup.read_text(encoding="utf-8", errors="replace")
            )
        except (OSError, ValueError):
            pass
        status = self.proc_root / str(pid) / "status"
        try:
            return parse_proc_status_memory(
                status.read_text(encoding="utf-8", errors="replace")
            )
        except (OSError, ValueError) as exc:
            raise MeasurementError(f"cannot read memory for pid {pid}: {exc}") from exc

    def read_tree_memory(
        self, root_pid: int, include_children: bool
    ) -> tuple[MemorySnapshot, int]:
        pids = [root_pid]
        if include_children:
            pids.extend(self.list_descendants(root_pid))
        rss = 0
        pss_sum = 0
        pss_known = True
        pdirty_sum = 0
        pdirty_known = True
        swap_sum = 0
        swap_known = True
        alive_count = 0
        for idx, pid in enumerate(pids):
            try:
                snap = self.read_memory(pid)
            except MeasurementError:
                if idx == 0:
                    raise
                continue
            alive_count += 1
            rss += snap.rss_bytes
            if snap.pss_bytes is None:
                pss_known = False
            else:
                pss_sum += snap.pss_bytes
            if snap.private_dirty_bytes is None:
                pdirty_known = False
            else:
                pdirty_sum += snap.private_dirty_bytes
            if snap.swap_bytes is None:
                swap_known = False
            else:
                swap_sum += snap.swap_bytes
        return (
            MemorySnapshot(
                rss_bytes=rss,
                pss_bytes=pss_sum if pss_known else None,
                private_dirty_bytes=pdirty_sum if pdirty_known else None,
                swap_bytes=swap_sum if swap_known else None,
            ),
            alive_count,
        )

    def read_memmap(
        self, root_pid: int, include_children: bool
    ) -> MemMapSummary | None:
        pids = [root_pid]
        if include_children:
            pids.extend(self.list_descendants(root_pid))
        merged_cats: dict[str, dict[str, int]] = {}
        merged_maps: dict[tuple[str, str], list[int]] = {}
        any_read = False
        for pid in pids:
            smaps_path = self.proc_root / str(pid) / "smaps"
            exe_path: str | None = None
            try:
                exe_path = os.readlink(self.proc_root / str(pid) / "exe")
            except OSError:
                exe_path = None
            try:
                text = smaps_path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            any_read = True
            summary = parse_smaps(text, exe_path=exe_path)
            for cat_name, vals in summary.categories.items():
                dst = merged_cats.setdefault(
                    cat_name, {"rss_bytes": 0, "pss_bytes": 0, "private_dirty_bytes": 0}
                )
                for key, val in vals.items():
                    dst[key] = dst.get(key, 0) + val
            for entry in summary.top_mappings:
                bucket = merged_maps.setdefault((entry.name, entry.category), [0, 0, 0])
                bucket[0] += entry.rss_bytes
                bucket[1] += entry.pss_bytes or 0
                bucket[2] += entry.private_dirty_bytes or 0
        if not any_read:
            return None
        top_mappings = [
            MappingEntry(
                name=name,
                category=cat,
                rss_bytes=vals[0],
                pss_bytes=vals[1],
                private_dirty_bytes=vals[2],
            )
            for (name, cat), vals in merged_maps.items()
        ]
        top_mappings.sort(key=lambda item: (-item.rss_bytes, item.name))
        return MemMapSummary(categories=merged_cats, top_mappings=top_mappings)

    def visible_process_count(self) -> int | None:
        try:
            return sum(1 for entry in self.proc_root.iterdir() if entry.name.isdigit())
        except OSError:
            return None


class MacOSProbe:
    """Read-only macOS process probe using ps and vmmap."""

    def __init__(self) -> None:
        self.last_vmmap_error: str | None = None

    def _run_detail(
        self, cmd: list[str], timeout: float = 10.0
    ) -> tuple[str | None, str]:
        try:
            proc = subprocess.run(
                cmd,
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired) as exc:
            return None, str(exc)
        if proc.returncode != 0:
            err = (
                proc.stderr.strip() or proc.stdout.strip() or f"exit {proc.returncode}"
            )
            return None, err
        return proc.stdout, ""

    def _run(self, cmd: list[str], timeout: float = 10.0) -> str | None:
        out, _ = self._run_detail(cmd, timeout=timeout)
        return out

    def is_alive(self, pid: int) -> bool:
        out = self._run(["ps", "-p", str(pid), "-o", "state="])
        if out is None or not out.strip():
            return False
        return not out.strip().startswith("Z")

    def list_all_processes(self) -> dict[int, tuple[int, int]]:
        out = self._run(["ps", "-axo", "pid=,ppid=,rss="])
        if out is None:
            raise MeasurementError("failed to run ps on macOS")
        return parse_macos_ps_processes(out)

    def list_tree_pids(
        self, root_pid: int, include_children: bool
    ) -> tuple[list[int], dict[int, tuple[int, int]]]:
        procs = self.list_all_processes()
        if root_pid not in procs:
            raise MeasurementError(f"process {root_pid} is not running")
        if not include_children:
            return [root_pid], procs
        children_by_ppid: dict[int, list[int]] = collections.defaultdict(list)
        for pid, (ppid, _) in procs.items():
            children_by_ppid[ppid].append(pid)
        pids = [root_pid]
        queue = collections.deque(children_by_ppid.get(root_pid, []))
        seen = {root_pid}
        while queue:
            pid = queue.popleft()
            if pid in seen:
                continue
            seen.add(pid)
            pids.append(pid)
            queue.extend(children_by_ppid.get(pid, []))
        return pids, procs

    def read_tree_memory(
        self, root_pid: int, include_children: bool, query_footprint: bool = False
    ) -> tuple[MemorySnapshot, int]:
        pids, procs = self.list_tree_pids(root_pid, include_children)
        rss = sum(procs[pid][1] for pid in pids if pid in procs)
        footprint: int | None = None
        footprint_peak: int | None = None
        if query_footprint:
            fp_sum = 0
            fp_peak_sum = 0
            fp_ok = True
            fp_peak_ok = True
            for pid in pids:
                fp, fp_peak, _ = self.read_vmmap(pid)
                if fp is None:
                    fp_ok = False
                else:
                    fp_sum += fp
                if fp_peak is None:
                    fp_peak_ok = False
                else:
                    fp_peak_sum += fp_peak
            footprint = fp_sum if fp_ok else None
            footprint_peak = fp_peak_sum if fp_peak_ok else None
        return (
            MemorySnapshot(
                rss_bytes=rss,
                footprint_bytes=footprint,
                footprint_peak_bytes=footprint_peak,
            ),
            len(pids),
        )

    def read_process_cpu_seconds(self, pid: int) -> float | None:
        out = self._run(["ps", "-p", str(pid), "-o", "time="])
        if out is None:
            return None
        return parse_macos_ps_time(out)

    def read_threads(self, pid: int) -> list[MacThreadRow]:
        out = self._run(["ps", "-M", "-p", str(pid), "-o", "%cpu=,time="])
        if out is None:
            return []
        return parse_macos_ps_threads(out)

    def read_vmmap(
        self, pid: int
    ) -> tuple[int | None, int | None, MemMapSummary | None]:
        out, err = self._run_detail(["vmmap", "--summary", str(pid)], timeout=15.0)
        if out is None:
            self.last_vmmap_error = f"vmmap failed for pid {pid}: {err}"
            return None, None, None
        fp, fp_peak, summary = parse_macos_vmmap_summary(out)
        return fp, fp_peak, summary

    def read_memmap(
        self, root_pid: int, include_children: bool
    ) -> tuple[int | None, int | None, MemMapSummary | None]:
        pids, _ = self.list_tree_pids(root_pid, include_children)
        merged_cats: dict[str, dict[str, int]] = {}
        merged_maps: dict[tuple[str, str], list[int]] = {}
        fp_total = 0
        fp_ok = True
        fp_peak_total = 0
        fp_peak_ok = True
        any_summary = False
        for pid in pids:
            fp, fp_peak, summary = self.read_vmmap(pid)
            if fp is None:
                fp_ok = False
            else:
                fp_total += fp
            if fp_peak is None:
                fp_peak_ok = False
            else:
                fp_peak_total += fp_peak
            if summary is None:
                continue
            any_summary = True
            for cat_name, vals in summary.categories.items():
                dst = merged_cats.setdefault(
                    cat_name, {"rss_bytes": 0, "private_dirty_bytes": 0}
                )
                for key, val in vals.items():
                    dst[key] = dst.get(key, 0) + val
            for entry in summary.top_mappings:
                bucket = merged_maps.setdefault((entry.name, entry.category), [0, 0])
                bucket[0] += entry.rss_bytes
                bucket[1] += entry.private_dirty_bytes or 0
        summary_out: MemMapSummary | None = None
        if any_summary:
            top = [
                MappingEntry(
                    name=name,
                    category=cat,
                    rss_bytes=vals[0],
                    private_dirty_bytes=vals[1],
                )
                for (name, cat), vals in merged_maps.items()
            ]
            top.sort(key=lambda item: (-item.rss_bytes, item.name))
            summary_out = MemMapSummary(categories=merged_cats, top_mappings=top)
        return (
            fp_total if fp_ok else None,
            fp_peak_total if fp_peak_ok else None,
            summary_out,
        )

    def visible_process_count(self) -> int | None:
        out = self._run(["ps", "-axo", "pid="])
        if out is None:
            return None
        return sum(1 for line in out.splitlines() if line.strip().isdigit())


def terminate_process_group(
    pid: int, grace_seconds: float = 2.0, proc: subprocess.Popen[Any] | None = None
) -> None:
    """Terminate a process group cleanly with SIGTERM, then SIGKILL after grace."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(pid, sig)
        except ProcessLookupError:
            return
        except PermissionError:
            try:
                os.kill(pid, sig)
            except ProcessLookupError:
                return
        if sig == signal.SIGTERM:
            deadline = time.monotonic() + grace_seconds
            while time.monotonic() < deadline:
                if proc is not None:
                    proc.poll()
                try:
                    os.killpg(pid, 0)
                except ProcessLookupError:
                    return
                except PermissionError:
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        return
                time.sleep(0.05)


class TargetLauncher:
    """Launches and tears down a target command in plain, PTY, or Xvfb mode."""

    def __init__(self, config: MeasureConfig) -> None:
        self.config = config
        self.proc: subprocess.Popen[bytes] | None = None
        self.xvfb_proc: subprocess.Popen[bytes] | None = None
        self.display_str: str | None = None
        self.temp_dir: str | None = None
        self.log_path: str | None = None
        self._stack = contextlib.ExitStack()
        self._log_fh: Any = None
        self._pty_master: int | None = None
        self._pty_thread: threading.Thread | None = None
        self._pty_stop = threading.Event()
        self._env: dict[str, str] = {}

    @property
    def pid(self) -> int:
        if self.proc is None:
            raise MeasurementError("target process was not started")
        return self.proc.pid

    def __enter__(self) -> TargetLauncher:  # noqa: PYI034
        try:
            self.start()
        except BaseException:
            self.stop()
            raise
        return self

    def __exit__(self, exc_type: object, exc: object, tb: object) -> None:
        self.stop()

    def _build_env(self) -> dict[str, str]:
        env = dict(os.environ)
        for key in self.config.unset_env:
            env.pop(key, None)
        if self.config.isolate_env or self.config.isolate_home:
            assert self.temp_dir is not None
            for var, sub in (
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_CACHE_HOME", "cache"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_DATA_HOME", "data"),
            ):
                path = os.path.join(self.temp_dir, sub)
                os.makedirs(path, exist_ok=True)
                env[var] = path
            if self.config.isolate_home:
                home_dir = os.path.join(self.temp_dir, "home")
                os.makedirs(home_dir, exist_ok=True)
                env["HOME"] = home_dir
        if self.config.mode == "xvfb":
            env.pop("WAYLAND_DISPLAY", None)
            env.pop("WAYLAND_SOCKET", None)
            if self.display_str is not None:
                env["DISPLAY"] = self.display_str
        if self.config.mode == "pty":
            env.setdefault("TERM", "xterm-256color")
            env["COLUMNS"] = str(self.config.cols)
            env["LINES"] = str(self.config.rows)
        for item in self.config.env:
            if "=" not in item:
                raise MeasurementError(f"--env expects KEY=VALUE, got {item!r}")
            key, value = item.split("=", 1)
            env[key] = value
        return env

    def _start_xvfb(self) -> None:
        if not sys.platform.startswith("linux"):
            raise MeasurementError("--mode xvfb is only supported on Linux")
        xvfb_bin = shutil.which("Xvfb")
        if not xvfb_bin:
            raise MeasurementError("--mode xvfb requires Xvfb on PATH")
        assert self.temp_dir is not None
        xvfb_log_path = Path(self.temp_dir) / "xvfb.log"
        xvfb_err_fh = self._stack.enter_context(xvfb_log_path.open("wb"))

        def read_xvfb_err() -> str:
            try:
                return xvfb_log_path.read_text(
                    encoding="utf-8", errors="replace"
                ).strip()
            except OSError:
                return ""

        if self.config.display is not None:
            self.display_str = f":{self.config.display}"
            self.xvfb_proc = subprocess.Popen(
                [
                    xvfb_bin,
                    self.display_str,
                    "-screen",
                    "0",
                    self.config.screen,
                    "-nolisten",
                    "tcp",
                ],
                stdout=subprocess.DEVNULL,
                stderr=xvfb_err_fh,
                start_new_session=True,
            )
            time.sleep(0.5)
            if self.xvfb_proc.poll() is not None:
                raise MeasurementError(
                    f"Xvfb failed to start on {self.display_str}: {read_xvfb_err()}"
                )
            return

        read_fd, write_fd = os.pipe()
        try:
            self.xvfb_proc = subprocess.Popen(
                [
                    xvfb_bin,
                    "-displayfd",
                    str(write_fd),
                    "-screen",
                    "0",
                    self.config.screen,
                    "-nolisten",
                    "tcp",
                ],
                stdout=subprocess.DEVNULL,
                stderr=xvfb_err_fh,
                pass_fds=(write_fd,),
                start_new_session=True,
            )
        finally:
            os.close(write_fd)

        try:
            deadline = time.monotonic() + 10.0
            buf = b""
            while time.monotonic() < deadline:
                remaining = max(0.05, deadline - time.monotonic())
                ready, _, _ = select.select([read_fd], [], [], remaining)
                if ready:
                    chunk = os.read(read_fd, 64)
                    if not chunk:
                        break
                    buf += chunk
                    if b"\n" in buf:
                        break
                if self.xvfb_proc.poll() is not None:
                    break
        finally:
            os.close(read_fd)

        disp_num = buf.decode("ascii", errors="replace").strip()
        if not disp_num.isdigit() or self.xvfb_proc.poll() is not None:
            err = read_xvfb_err()
            raise MeasurementError(
                f"Xvfb did not become ready: {err or 'no display number received'}"
            )
        self.display_str = f":{disp_num}"

    def _drain_pty(self, master_fd: int) -> None:
        while not self._pty_stop.is_set():
            try:
                ready, _, _ = select.select([master_fd], [], [], 0.1)
            except (OSError, ValueError):
                break
            if not ready:
                continue
            try:
                chunk = os.read(master_fd, 4096)
            except OSError:
                break
            if not chunk:
                break
            if self._log_fh is not None:
                try:
                    self._log_fh.write(chunk)
                    self._log_fh.flush()
                except (OSError, ValueError):
                    pass

    def start(self) -> None:
        self.temp_dir = tempfile.mkdtemp(prefix="cpu-mem-measure-")
        if self.config.log_file:
            self.log_path = self.config.log_file
            Path(self.log_path).parent.mkdir(parents=True, exist_ok=True)
        else:
            self.log_path = os.path.join(self.temp_dir, "target.log")
        self._log_fh = self._stack.enter_context(Path(self.log_path).open("wb"))  # noqa: SIM115

        if self.config.mode == "xvfb":
            self._start_xvfb()

        self._env = self._build_env()

        if self.config.mode == "pty":
            master_fd, slave_fd = pty.openpty()
            winsize = struct.pack("HHHH", self.config.rows, self.config.cols, 0, 0)
            fcntl.ioctl(slave_fd, termios.TIOCSWINSZ, winsize)
            self._pty_master = master_fd
            try:
                self.proc = subprocess.Popen(
                    self.config.command,
                    stdin=slave_fd,
                    stdout=slave_fd,
                    stderr=slave_fd,
                    cwd=self.config.cwd,
                    env=self._env,
                    start_new_session=True,
                )
            except OSError as exc:
                os.close(slave_fd)
                raise MeasurementError(f"failed to launch target: {exc}") from exc
            os.close(slave_fd)
            self._pty_thread = threading.Thread(
                target=self._drain_pty, args=(master_fd,), daemon=True
            )
            self._pty_thread.start()
        else:
            try:
                self.proc = subprocess.Popen(
                    self.config.command,
                    stdin=subprocess.DEVNULL,
                    stdout=self._log_fh,
                    stderr=subprocess.STDOUT,
                    cwd=self.config.cwd,
                    env=self._env,
                    start_new_session=True,
                )
            except OSError as exc:
                raise MeasurementError(f"failed to launch target: {exc}") from exc

    def wait_ready(self) -> None:
        if not self.config.ready_cmd and not self.config.ready_window:
            return
        if self.config.ready_window and not shutil.which("xwininfo"):
            raise MeasurementError("--ready-window requires xwininfo on PATH")
        deadline = time.monotonic() + self.config.ready_timeout
        while True:
            if self.proc is not None and self.proc.poll() is not None:
                raise MeasurementError(
                    f"target exited with code {self.proc.returncode} before becoming ready\n"
                    + self.read_log_tail()
                )
            ready = True
            remaining = max(0.1, deadline - time.monotonic())
            if self.config.ready_window:
                try:
                    check = subprocess.run(
                        ["xwininfo", "-root", "-tree"],
                        stdout=subprocess.PIPE,
                        stderr=subprocess.DEVNULL,
                        text=True,
                        env=self._env,
                        timeout=remaining,
                        check=False,
                    )
                    if (
                        check.returncode != 0
                        or self.config.ready_window not in check.stdout
                    ):
                        ready = False
                except subprocess.TimeoutExpired:
                    ready = False
            if ready and self.config.ready_cmd:
                remaining = max(0.1, deadline - time.monotonic())
                try:
                    check = subprocess.run(
                        self.config.ready_cmd,
                        shell=True,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                        env=self._env,
                        cwd=self.config.cwd,
                        timeout=remaining,
                        check=False,
                    )
                    if check.returncode != 0:
                        ready = False
                except subprocess.TimeoutExpired:
                    ready = False
            if ready:
                return
            if time.monotonic() >= deadline:
                raise MeasurementError(
                    f"readiness check timed out after {self.config.ready_timeout:.1f}s\n"
                    + self.read_log_tail()
                )
            time.sleep(0.2)

    def read_log_tail(self, max_bytes: int = 4096) -> str:
        if not self.log_path or not os.path.exists(self.log_path):
            return ""
        try:
            with open(self.log_path, "rb") as fh:
                fh.seek(0, os.SEEK_END)
                size = fh.tell()
                fh.seek(max(0, size - max_bytes))
                text = fh.read().decode("utf-8", errors="replace").strip()
            return f"--- target log tail ---\n{text}" if text else ""
        except OSError:
            return ""

    def stop(self) -> None:
        old_int = signal.getsignal(signal.SIGINT)
        old_term = signal.getsignal(signal.SIGTERM)
        is_main_thread = threading.current_thread() is threading.main_thread()
        if is_main_thread:
            signal.signal(signal.SIGINT, signal.SIG_IGN)
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
        try:
            self._pty_stop.set()
            if self.proc is not None:
                # Always signal the process group even if leader already exited,
                # so helper children spawned by a crashing target are reaped too.
                terminate_process_group(self.proc.pid, proc=self.proc)
                try:
                    self.proc.wait(timeout=2.0)
                except subprocess.TimeoutExpired:
                    pass
                self.proc = None

            if self._pty_thread is not None:
                self._pty_thread.join(timeout=1.0)
                self._pty_thread = None
            if self._pty_master is not None:
                try:
                    os.close(self._pty_master)
                except OSError:
                    pass
                self._pty_master = None

            if self.xvfb_proc is not None:
                terminate_process_group(self.xvfb_proc.pid, proc=self.xvfb_proc)
                try:
                    self.xvfb_proc.wait(timeout=2.0)
                except subprocess.TimeoutExpired:
                    pass
                self.xvfb_proc = None

            self._stack.close()
            self._log_fh = None

            if self.temp_dir and os.path.exists(self.temp_dir):
                shutil.rmtree(self.temp_dir, ignore_errors=True)
                self.temp_dir = None
        finally:
            if is_main_thread:
                signal.signal(signal.SIGINT, old_int)
                signal.signal(signal.SIGTERM, old_term)


def collect_host_context(visible_procs: int | None) -> dict[str, Any]:
    load_avg: list[float] | None = None
    try:
        load_avg = [round(v, 2) for v in os.getloadavg()]
    except (OSError, AttributeError):
        load_avg = None
    return {
        "platform": sys.platform,
        "system": platform.system(),
        "release": platform.release(),
        "machine": platform.machine(),
        "cpu_count": os.cpu_count(),
        "load_avg": load_avg,
        "visible_processes": visible_procs,
    }


def evaluate_gates(report: dict[str, Any], gates: GateConfig) -> list[dict[str, Any]]:
    """Evaluate configured budget thresholds against a completed measurement report."""
    checks: list[dict[str, Any]] = []
    mem = report["memory"]
    cpu = report["cpu"]

    if gates.max_rss_bytes is not None:
        actual = mem["peak_rss_bytes"]
        passed = actual <= gates.max_rss_bytes
        checks.append(
            {
                "metric": "peak_rss_bytes",
                "actual": actual,
                "limit": gates.max_rss_bytes,
                "passed": passed,
                "message": (
                    f"peak RSS {format_bytes(actual)} "
                    f"{'<=' if passed else '>'} {format_bytes(gates.max_rss_bytes)}"
                ),
            }
        )

    if gates.max_pss_bytes is not None:
        actual = mem.get("peak_pss_bytes")
        if actual is None:
            raise MeasurementError(
                "--max-pss requested, but PSS is unavailable on this platform/process"
            )
        passed = actual <= gates.max_pss_bytes
        checks.append(
            {
                "metric": "peak_pss_bytes",
                "actual": actual,
                "limit": gates.max_pss_bytes,
                "passed": passed,
                "message": (
                    f"peak PSS {format_bytes(actual)} "
                    f"{'<=' if passed else '>'} {format_bytes(gates.max_pss_bytes)}"
                ),
            }
        )

    if gates.max_footprint_bytes is not None:
        actual = mem.get("peak_footprint_bytes")
        if actual is None:
            detail = report.get("memmap_error")
            suffix = f" ({detail})" if detail else ""
            raise MeasurementError(
                "--max-footprint requested, but physical footprint is unavailable on this platform/process"
                + suffix
            )
        passed = actual <= gates.max_footprint_bytes
        checks.append(
            {
                "metric": "peak_footprint_bytes",
                "actual": actual,
                "limit": gates.max_footprint_bytes,
                "passed": passed,
                "message": (
                    f"peak footprint {format_bytes(actual)} "
                    f"{'<=' if passed else '>'} {format_bytes(gates.max_footprint_bytes)}"
                ),
            }
        )

    if gates.max_growth_bytes is not None:
        actual = mem["rss_growth_bytes"]
        passed = actual <= gates.max_growth_bytes
        checks.append(
            {
                "metric": "rss_growth_bytes",
                "actual": actual,
                "limit": gates.max_growth_bytes,
                "passed": passed,
                "message": (
                    f"RSS growth {format_bytes(actual)} "
                    f"{'<=' if passed else '>'} {format_bytes(gates.max_growth_bytes)}"
                ),
            }
        )

    if gates.max_cpu_pct is not None:
        actual = cpu["total_pct"]
        passed = actual <= gates.max_cpu_pct
        checks.append(
            {
                "metric": "cpu_pct",
                "actual": actual,
                "limit": gates.max_cpu_pct,
                "passed": passed,
                "message": f"CPU {actual:.2f}% {'<=' if passed else '>'} {gates.max_cpu_pct:.2f}%",
            }
        )

    return checks


def _sleep_checking_alive(seconds: float, check_alive: Any) -> None:
    deadline = time.monotonic() + seconds
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return
        time.sleep(min(0.2, remaining))
        check_alive()


def _measure_linux(
    pid: int, config: MeasureConfig, check_alive: Any, probe: LinuxProbe | None = None
) -> dict[str, Any]:
    probe = probe or LinuxProbe()
    if not probe.is_alive(pid):
        raise MeasurementError(f"process {pid} is not running")

    _sleep_checking_alive(config.warmup, check_alive)
    if not probe.is_alive(pid):
        raise MeasurementError(f"process {pid} exited during warmup")

    def snapshot_cpu_tree() -> tuple[
        dict[int, ProcStat],
        dict[tuple[int, int], ProcStat],
        dict[tuple[int, int], tuple[int, int]],
    ]:
        pids = [pid]
        if config.include_children:
            pids.extend(probe.list_descendants(pid))
        proc_stats: dict[int, ProcStat] = {}
        thread_stats: dict[tuple[int, int], ProcStat] = {}
        thread_sw: dict[tuple[int, int], tuple[int, int]] = {}
        for idx, p in enumerate(pids):
            try:
                proc_stats[p] = probe.read_stat(p)
            except MeasurementError:
                if idx == 0:
                    raise
                continue
            for tid, tst in probe.read_threads(p).items():
                thread_stats[(p, tid)] = tst
            for tid, sw in probe.read_thread_switches(p).items():
                thread_sw[(p, tid)] = sw
        return proc_stats, thread_stats, thread_sw

    start_procs, start_threads, start_sw = snapshot_cpu_tree()
    t_start = time.monotonic()

    rss_samples: list[int] = []
    pss_samples: list[int] = []
    pdirty_samples: list[int] = []
    swap_samples: list[int] = []
    max_procs_seen = 1

    sample_deadline = t_start + config.duration
    while True:
        check_alive()
        snap, proc_count = probe.read_tree_memory(pid, config.include_children)
        rss_samples.append(snap.rss_bytes)
        if snap.pss_bytes is not None:
            pss_samples.append(snap.pss_bytes)
        if snap.private_dirty_bytes is not None:
            pdirty_samples.append(snap.private_dirty_bytes)
        if snap.swap_bytes is not None:
            swap_samples.append(snap.swap_bytes)
        max_procs_seen = max(max_procs_seen, proc_count)

        now = time.monotonic()
        if now >= sample_deadline:
            break
        sleep_for = min(config.interval, sample_deadline - now)
        if sleep_for > 0:
            _sleep_checking_alive(sleep_for, check_alive)

    t_end = time.monotonic()
    elapsed = max(t_end - t_start, 1e-6)
    end_procs, end_threads, end_sw = snapshot_cpu_tree()

    # Compute CPU ticks across root (and descendants when requested).
    # Subtracting total start (utime+cutime) from total end (utime+cutime) cancels
    # pre-window warmup CPU when a child alive at start exits and is reaped into
    # its parent's cutime during the measurement window.
    if config.include_children:
        start_u = sum(st.utime + st.cutime for st in start_procs.values())
        end_u = sum(st.utime + st.cutime for st in end_procs.values())
        start_s = sum(st.stime + st.cstime for st in start_procs.values())
        end_s = sum(st.stime + st.cstime for st in end_procs.values())
        user_ticks = max(0, end_u - start_u)
        sys_ticks = max(0, end_s - start_s)
    else:
        user_ticks = max(0, end_procs[pid].utime - start_procs[pid].utime)
        sys_ticks = max(0, end_procs[pid].stime - start_procs[pid].stime)

    scale = 100.0 / (probe.clk_tck * elapsed)
    user_pct = user_ticks * scale
    sys_pct = sys_ticks * scale
    total_pct = user_pct + sys_pct

    threads: list[ThreadCPU] = []
    for (p, tid), end_tst in end_threads.items():
        start_tst = start_threads.get((p, tid))
        du = max(0, end_tst.utime - (start_tst.utime if start_tst else 0))
        ds = max(0, end_tst.stime - (start_tst.stime if start_tst else 0))
        if du + ds > 0:
            u_p = du * scale
            s_p = ds * scale
            threads.append(
                ThreadCPU(
                    tid=tid,
                    name=end_tst.comm,
                    user_pct=u_p,
                    system_pct=s_p,
                    total_pct=u_p + s_p,
                    pid=p if config.include_children else None,
                )
            )
    threads.sort(key=lambda t: (-t.total_pct, t.tid))

    vol_delta = 0
    nonvol_delta = 0
    for key, (ev, env) in end_sw.items():
        sv, snv = start_sw.get(key, (0, 0))
        vol_delta += max(0, ev - sv)
        nonvol_delta += max(0, env - snv)

    memmap = probe.read_memmap(pid, config.include_children) if config.memmap else None
    host = collect_host_context(probe.visible_process_count())

    memory_dict: dict[str, Any] = {
        "samples": len(rss_samples),
        "start_rss_bytes": rss_samples[0],
        "end_rss_bytes": rss_samples[-1],
        "peak_rss_bytes": max(rss_samples),
        "median_rss_bytes": round(statistics.median(rss_samples)),
        "rss_growth_bytes": rss_samples[-1] - rss_samples[0],
        "rss_growth_bytes_per_sec": round(
            (rss_samples[-1] - rss_samples[0]) / elapsed, 2
        ),
        "peak_pss_bytes": max(pss_samples) if pss_samples else None,
        "end_pss_bytes": pss_samples[-1] if pss_samples else None,
        "peak_private_dirty_bytes": max(pdirty_samples) if pdirty_samples else None,
        "peak_swap_bytes": max(swap_samples) if swap_samples else None,
        "peak_footprint_bytes": None,
        "end_footprint_bytes": None,
    }

    return {
        "version": SCRIPT_VERSION,
        "pid": pid,
        "include_children": config.include_children,
        "max_processes_observed": max_procs_seen,
        "warmup_seconds": config.warmup,
        "elapsed_seconds": round(elapsed, 3),
        "cpu": {
            "total_pct": round(total_pct, 3),
            "user_pct": round(user_pct, 3),
            "system_pct": round(sys_pct, 3),
            "thread_count": len(end_threads),
            "voluntary_switches_per_sec": round(vol_delta / elapsed, 2),
            "nonvoluntary_switches_per_sec": round(nonvol_delta / elapsed, 2),
            "context_switches_per_sec": round((vol_delta + nonvol_delta) / elapsed, 2),
            "threads": [t.to_dict() for t in threads],
        },
        "memory": memory_dict,
        "memmap": memmap.to_dict(top_n=config.top_maps) if memmap else None,
        "host": host,
    }


def _measure_macos(
    pid: int, config: MeasureConfig, check_alive: Any, probe: MacOSProbe | None = None
) -> dict[str, Any]:
    probe = probe or MacOSProbe()
    if not probe.is_alive(pid):
        raise MeasurementError(f"process {pid} is not running")

    _sleep_checking_alive(config.warmup, check_alive)
    if not probe.is_alive(pid):
        raise MeasurementError(f"process {pid} exited during warmup")

    def snapshot_cpu() -> dict[int, float]:
        pids, _ = probe.list_tree_pids(pid, config.include_children)
        totals: dict[int, float] = {}
        for p in pids:
            sec = probe.read_process_cpu_seconds(p)
            if sec is not None:
                totals[p] = sec
        return totals

    start_cpu_by_pid = snapshot_cpu()
    t_start = time.monotonic()

    rss_samples: list[int] = []
    footprint_samples: list[int] = []
    footprint_peak_reported: int | None = None
    max_procs_seen = 1
    query_fp_each_tick = config.gates.max_footprint_bytes is not None

    sample_deadline = t_start + config.duration
    while True:
        check_alive()
        snap, proc_count = probe.read_tree_memory(
            pid, config.include_children, query_footprint=query_fp_each_tick
        )
        rss_samples.append(snap.rss_bytes)
        if snap.footprint_bytes is not None:
            footprint_samples.append(snap.footprint_bytes)
        if snap.footprint_peak_bytes is not None:
            footprint_peak_reported = max(
                footprint_peak_reported or 0, snap.footprint_peak_bytes
            )
        max_procs_seen = max(max_procs_seen, proc_count)

        now = time.monotonic()
        if now >= sample_deadline:
            break
        sleep_for = min(config.interval, sample_deadline - now)
        if sleep_for > 0:
            _sleep_checking_alive(sleep_for, check_alive)

    t_end = time.monotonic()
    elapsed = max(t_end - t_start, 1e-6)
    end_cpu_by_pid = snapshot_cpu()

    total_cpu_sec = 0.0
    for p, end_sec in end_cpu_by_pid.items():
        total_cpu_sec += max(0.0, end_sec - start_cpu_by_pid.get(p, 0.0))
    total_pct = (total_cpu_sec / elapsed) * 100.0

    threads: list[ThreadCPU] = []
    thread_count = 0
    for p in end_cpu_by_pid:
        end_rows = probe.read_threads(p)
        thread_count += len(end_rows)
        for row in end_rows:
            if row.cpu_pct > 0:
                threads.append(
                    ThreadCPU(
                        tid=row.index,
                        name=f"thread#{row.index}",
                        user_pct=None,
                        system_pct=None,
                        total_pct=row.cpu_pct,
                        pid=p if config.include_children else None,
                    )
                )
    threads.sort(key=lambda t: (-t.total_pct, t.tid))

    # End-of-window vmmap for footprint + optional memmap (avoids task_suspend during sampling).
    end_fp, end_fp_peak, memmap_summary = probe.read_memmap(
        pid, config.include_children
    )
    if end_fp is not None:
        footprint_samples.append(end_fp)
    if end_fp_peak is not None:
        footprint_peak_reported = max(footprint_peak_reported or 0, end_fp_peak)

    peak_fp = None
    if footprint_samples or footprint_peak_reported is not None:
        candidates = list(footprint_samples)
        if footprint_peak_reported is not None:
            candidates.append(footprint_peak_reported)
        peak_fp = max(candidates)

    host = collect_host_context(probe.visible_process_count())
    memory_dict: dict[str, Any] = {
        "samples": len(rss_samples),
        "start_rss_bytes": rss_samples[0],
        "end_rss_bytes": rss_samples[-1],
        "peak_rss_bytes": max(rss_samples),
        "median_rss_bytes": round(statistics.median(rss_samples)),
        "rss_growth_bytes": rss_samples[-1] - rss_samples[0],
        "rss_growth_bytes_per_sec": round(
            (rss_samples[-1] - rss_samples[0]) / elapsed, 2
        ),
        "peak_pss_bytes": None,
        "end_pss_bytes": None,
        "peak_private_dirty_bytes": None,
        "peak_swap_bytes": None,
        "peak_footprint_bytes": peak_fp,
        "end_footprint_bytes": end_fp,
    }

    report: dict[str, Any] = {
        "version": SCRIPT_VERSION,
        "pid": pid,
        "include_children": config.include_children,
        "max_processes_observed": max_procs_seen,
        "warmup_seconds": config.warmup,
        "elapsed_seconds": round(elapsed, 3),
        "cpu": {
            "total_pct": round(total_pct, 3),
            "user_pct": None,
            "system_pct": None,
            "thread_count": thread_count,
            "voluntary_switches_per_sec": None,
            "nonvoluntary_switches_per_sec": None,
            "context_switches_per_sec": None,
            "threads": [t.to_dict() for t in threads],
        },
        "memory": memory_dict,
        "memmap": memmap_summary.to_dict(top_n=config.top_maps)
        if (config.memmap and memmap_summary)
        else None,
        "host": host,
    }
    if probe.last_vmmap_error and (
        config.memmap or config.gates.max_footprint_bytes is not None
    ):
        report["memmap_error"] = probe.last_vmmap_error
    return report


def validate_config(config: MeasureConfig) -> None:
    if config.pid is not None and config.command:
        raise MeasurementError("pass either --pid or a command to launch, not both")
    if config.pid is None and not config.command:
        raise MeasurementError("pass either --pid PID or -- <command ...>")
    if config.pid is not None:
        if config.mode != "plain":
            raise MeasurementError("--mode cannot be combined with --pid")
        if config.isolate_env or config.isolate_home:
            raise MeasurementError(
                "--isolate-env/--isolate-home cannot be combined with --pid"
            )
        if config.ready_cmd or config.ready_window:
            raise MeasurementError(
                "--ready-cmd/--ready-window cannot be combined with --pid"
            )
    if config.warmup < 0:
        raise MeasurementError("--warmup must be >= 0")
    if config.duration <= 0:
        raise MeasurementError("--duration must be > 0")
    if config.interval <= 0:
        raise MeasurementError("--interval must be > 0")
    if config.ready_timeout <= 0:
        raise MeasurementError("--ready-timeout must be > 0")


def measure_target(config: MeasureConfig) -> tuple[dict[str, Any], int]:
    """Run one complete measurement and gate evaluation. Returns (report, exit_code)."""
    validate_config(config)
    if not (sys.platform.startswith("linux") or sys.platform == "darwin"):
        raise MeasurementError(
            f"unsupported platform: {sys.platform} (Linux and macOS only)"
        )

    def run_probe(pid: int, check_alive: Any) -> dict[str, Any]:
        if sys.platform.startswith("linux"):
            return _measure_linux(pid, config, check_alive)
        return _measure_macos(pid, config, check_alive)

    if config.pid is not None:
        target_pid = config.pid
        live_probe: Any = (
            LinuxProbe() if sys.platform.startswith("linux") else MacOSProbe()
        )

        def check_attached() -> None:
            if not live_probe.is_alive(target_pid):
                raise MeasurementError(f"attached process {target_pid} exited")

        report = (
            _measure_linux(target_pid, config, check_attached, probe=live_probe)
            if sys.platform.startswith("linux")
            else _measure_macos(target_pid, config, check_attached, probe=live_probe)
        )
        report["target"] = {"type": "pid", "pid": target_pid}
    else:
        with TargetLauncher(config) as launcher:
            launcher.wait_ready()

            def check_launched() -> None:
                if launcher.proc is not None and launcher.proc.poll() is not None:
                    raise MeasurementError(
                        f"target exited prematurely with code {launcher.proc.returncode}\n"
                        + launcher.read_log_tail()
                    )

            report = run_probe(launcher.pid, check_launched)
        report["target"] = {
            "type": "command",
            "mode": config.mode,
            "command": config.command,
        }

    gate_results = evaluate_gates(report, config.gates)
    all_passed = all(item["passed"] for item in gate_results)
    report["gates"] = {
        "passed": all_passed,
        "checks": gate_results,
    }
    return report, (0 if all_passed else 1)


def format_human_report(
    report: dict[str, Any], top_threads: int = 15, top_maps: int = 15
) -> str:
    """Format a human-readable summary of a measurement report."""
    lines: list[str] = []
    target = report.get("target", {})
    if target.get("type") == "pid":
        target_desc = f"pid {target['pid']}"
    else:
        cmd_str = " ".join(shlex.quote(arg) for arg in target.get("command", []))
        target_desc = f"[{target.get('mode', 'plain')}] {cmd_str}"
    lines.append(
        f"Target: {target_desc} (warmup {report['warmup_seconds']:.1f}s, "
        f"sampled {report['elapsed_seconds']:.2f}s, samples={report['memory']['samples']})"
    )

    cpu = report["cpu"]
    cpu_parts = [f"CPU: {cpu['total_pct']:.2f}% of one core"]
    if cpu.get("user_pct") is not None and cpu.get("system_pct") is not None:
        cpu_parts.append(
            f"(user {cpu['user_pct']:.2f}%, system {cpu['system_pct']:.2f}%)"
        )
    cpu_parts.append(f"threads={cpu['thread_count']}")
    if cpu.get("context_switches_per_sec") is not None:
        cpu_parts.append(f"ctx_sw={cpu['context_switches_per_sec']:.1f}/s")
    lines.append(" ".join(cpu_parts))

    mem = report["memory"]
    lines.append(
        f"RSS: peak {format_bytes(mem['peak_rss_bytes'])} | "
        f"median {format_bytes(mem['median_rss_bytes'])} | "
        f"start {format_bytes(mem['start_rss_bytes'])} -> end {format_bytes(mem['end_rss_bytes'])} "
        f"(growth {format_bytes(mem['rss_growth_bytes'])})"
    )
    extra_mem: list[str] = []
    if mem.get("peak_pss_bytes") is not None:
        extra_mem.append(f"peak PSS {format_bytes(mem['peak_pss_bytes'])}")
    if mem.get("peak_private_dirty_bytes") is not None:
        extra_mem.append(
            f"peak Private_Dirty {format_bytes(mem['peak_private_dirty_bytes'])}"
        )
    if mem.get("peak_footprint_bytes") is not None:
        extra_mem.append(f"peak footprint {format_bytes(mem['peak_footprint_bytes'])}")
    if mem.get("peak_swap_bytes"):
        extra_mem.append(f"peak Swap {format_bytes(mem['peak_swap_bytes'])}")
    if extra_mem:
        lines.append("Memory detail: " + " | ".join(extra_mem))

    threads = cpu.get("threads") or []
    if threads:
        lines.append("Top threads:")
        for t in threads[:top_threads]:
            pid_suffix = f" [pid {t['pid']}]" if "pid" in t else ""
            split_str = (
                f" (user {t['user_pct']:5.2f}%, sys {t['system_pct']:5.2f}%)"
                if t.get("user_pct") is not None and t.get("system_pct") is not None
                else ""
            )
            lines.append(
                f"  {t['name']:<24} tid={t['tid']:<8} {t['total_pct']:6.2f}%{split_str}{pid_suffix}"
            )

    if report.get("memmap_error") and not report.get("memmap"):
        lines.append(f"Memory map unavailable: {report['memmap_error']}")

    memmap = report.get("memmap")
    if memmap:
        lines.append("Memory categories:")
        cats = sorted(
            memmap["categories"].items(),
            key=lambda kv: -kv[1].get("rss_bytes", 0),
        )
        for cat_name, vals in cats:
            pss_str = (
                f", PSS {format_bytes(vals['pss_bytes'])}"
                if "pss_bytes" in vals
                else ""
            )
            lines.append(
                f"  {cat_name:<14} RSS {format_bytes(vals['rss_bytes'])}{pss_str}"
            )
        lines.append("Top mappings:")
        for entry in memmap["top_mappings"][:top_maps]:
            lines.append(
                f"  {entry['name']:<36} [{entry['category']:<11}] {format_bytes(entry['rss_bytes'])}"
            )

    host = report.get("host") or {}
    host_bits = [f"{host.get('system', '?')} {host.get('release', '')}".strip()]
    if host.get("visible_processes") is not None:
        host_bits.append(f"procs={host['visible_processes']}")
    if host.get("load_avg") is not None:
        host_bits.append(f"load={host['load_avg']}")
    lines.append("Host: " + " | ".join(host_bits))

    checks = (report.get("gates") or {}).get("checks") or []
    for chk in checks:
        status = "PASS" if chk["passed"] else "FAIL"
        lines.append(f"{status}: {chk['message']}")

    return "\n".join(lines)


def add_common_measure_args(parser: argparse.ArgumentParser) -> None:
    """Register launch & sampling flags shared with compare.py and sweep.py."""
    parser.add_argument(
        "--mode",
        choices=("plain", "pty", "xvfb"),
        default="plain",
        help="Launch mode: plain (default), pty (TUI), or xvfb (Linux X11 GUI).",
    )
    parser.add_argument(
        "--cols", type=int, default=160, help="PTY columns (default: 160)."
    )
    parser.add_argument("--rows", type=int, default=55, help="PTY rows (default: 55).")
    parser.add_argument(
        "--screen",
        default="1600x1000x24",
        help="Xvfb screen geometry WxHxD (default: 1600x1000x24).",
    )
    parser.add_argument(
        "--display", type=int, default=None, help="Explicit Xvfb display number."
    )
    parser.add_argument(
        "--isolate-env",
        action="store_true",
        help="Use fresh temporary XDG_CONFIG_HOME/CACHE/STATE/DATA directories.",
    )
    parser.add_argument(
        "--isolate-home",
        action="store_true",
        help="Also isolate HOME inside the temporary directory (implies --isolate-env).",
    )
    parser.add_argument(
        "--cwd", default=None, help="Working directory for launched command."
    )
    parser.add_argument(
        "--env",
        action="append",
        default=[],
        metavar="KEY=VALUE",
        help="Extra environment variable for the target (repeatable).",
    )
    parser.add_argument(
        "--unset-env",
        action="append",
        default=[],
        metavar="KEY",
        help="Environment variable to remove before launch (repeatable).",
    )
    parser.add_argument(
        "--ready-cmd",
        default=None,
        help="Shell command polled until exit 0 before warm-up starts.",
    )
    parser.add_argument(
        "--ready-window",
        default=None,
        help="Substring to wait for in `xwininfo -root -tree` (Linux X11).",
    )
    parser.add_argument(
        "--ready-timeout",
        type=float,
        default=30.0,
        help="Readiness timeout in seconds (default: 30).",
    )
    parser.add_argument(
        "--warmup",
        type=float,
        default=5.0,
        help="Warm-up seconds before sampling starts (default: 5).",
    )
    parser.add_argument(
        "--duration",
        type=float,
        default=10.0,
        help="Sampling window in seconds (default: 10).",
    )
    parser.add_argument(
        "--interval",
        type=float,
        default=1.0,
        help="Memory sample interval in seconds (default: 1).",
    )
    parser.add_argument(
        "--include-children",
        action="store_true",
        help="Sum CPU and memory across descendant processes as well as the root PID.",
    )
    parser.add_argument(
        "--memmap",
        action="store_true",
        help="Capture memory-mapping attribution (Linux /proc/smaps, macOS vmmap).",
    )
    parser.add_argument(
        "--top-maps",
        type=int,
        default=15,
        help="Maximum mappings shown in output (default: 15).",
    )
    parser.add_argument(
        "--top-threads",
        type=int,
        default=15,
        help="Maximum threads shown in human output (default: 15).",
    )


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Measure process CPU and memory on Linux/macOS and optionally enforce CI gates.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=(
            "Exit codes:\n"
            "  0  Measurement succeeded and all configured gates passed.\n"
            "  1  Measurement succeeded and one or more gates failed.\n"
            "  2  Invalid args, unsupported platform, crash, readiness timeout, or unreadable metric.\n\n"
            "Examples:\n"
            "  measure.py --warmup 60 --duration 40 --mode xvfb --max-rss 100MB -- ./app\n"
            "  measure.py --pid 12345 --warmup 0 --duration 15 --memmap\n"
            "  measure.py --mode pty --isolate-env --json -- ./tui-app\n"
        ),
    )
    parser.add_argument(
        "--pid", type=int, default=None, help="Attach read-only to an existing PID."
    )
    add_common_measure_args(parser)
    parser.add_argument(
        "--log-file", default=None, help="Write launched target stdout/stderr to path."
    )
    parser.add_argument(
        "--max-rss",
        default=None,
        help="Fail (exit 1) if peak RSS exceeds size (e.g. 100MB).",
    )
    parser.add_argument(
        "--max-pss",
        default=None,
        help="Fail (exit 1) if peak PSS exceeds size (Linux).",
    )
    parser.add_argument(
        "--max-footprint",
        default=None,
        help="Fail (exit 1) if peak phys_footprint exceeds size (macOS).",
    )
    parser.add_argument(
        "--max-growth",
        default=None,
        help="Fail (exit 1) if RSS growth (end - start) exceeds size.",
    )
    parser.add_argument(
        "--max-cpu",
        type=float,
        default=None,
        help="Fail (exit 1) if CPU usage exceeds percentage of one core.",
    )
    parser.add_argument(
        "--json", action="store_true", help="Emit JSON report to stdout."
    )
    parser.add_argument(
        "--output", default=None, help="Also write JSON report to this file."
    )
    parser.add_argument(
        "command",
        nargs=argparse.REMAINDER,
        help="Command to launch (precede with `--` if the command has flags).",
    )
    return parser


def _parse_gate_size(raw: str | None, flag: str) -> int | None:
    if raw is None:
        return None
    try:
        return parse_size_bytes(raw)
    except ValueError as exc:
        raise MeasurementError(f"invalid value for {flag}: {exc}") from exc


def main(argv: list[str] | None = None) -> int:
    def _handle_sig(signum: int, _frame: Any) -> None:
        raise _SignalTerminate(128 + signum)

    signal.signal(signal.SIGINT, _handle_sig)
    signal.signal(signal.SIGTERM, _handle_sig)

    parser = build_arg_parser()
    args = parser.parse_args(argv)
    command = list(args.command)
    if command and command[0] == "--":
        command = command[1:]

    try:
        gates = GateConfig(
            max_rss_bytes=_parse_gate_size(args.max_rss, "--max-rss"),
            max_pss_bytes=_parse_gate_size(args.max_pss, "--max-pss"),
            max_footprint_bytes=_parse_gate_size(args.max_footprint, "--max-footprint"),
            max_growth_bytes=_parse_gate_size(args.max_growth, "--max-growth"),
            max_cpu_pct=args.max_cpu,
        )
        config = MeasureConfig(
            command=command,
            pid=args.pid,
            mode=args.mode,
            cols=args.cols,
            rows=args.rows,
            screen=args.screen,
            display=args.display,
            isolate_env=args.isolate_env,
            isolate_home=args.isolate_home,
            cwd=args.cwd,
            env=args.env,
            unset_env=args.unset_env,
            ready_cmd=args.ready_cmd,
            ready_window=args.ready_window,
            ready_timeout=args.ready_timeout,
            warmup=args.warmup,
            duration=args.duration,
            interval=args.interval,
            include_children=args.include_children,
            memmap=args.memmap,
            top_maps=args.top_maps,
            top_threads=args.top_threads,
            log_file=args.log_file,
            gates=gates,
        )
        report, exit_code = measure_target(config)
    except MeasurementError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2
    except _SignalTerminate as exc:
        return int(exc.code) if isinstance(exc.code, int) else 130

    if args.output:
        out_path = Path(args.output)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(
            format_human_report(
                report, top_threads=args.top_threads, top_maps=args.top_maps
            )
        )

    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
