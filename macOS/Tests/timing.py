"""Summarize current graphics.py --timing records by cache state."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
from statistics import median

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("paths", nargs="+", type=Path)
args = parser.parse_args()
groups = defaultdict(list)
for path in args.paths:
    for line in path.read_text().splitlines():
        row = json.loads(line)
        if (row.get("driver") != "kosmickrisp" or row.get("error") or row.get("images")
                or row["fields"] != row["requested_fields"] or "reference" in row):
            raise SystemExit("A failed session or synchronous readback cannot be used for timing")
        cache = row["gpu"].split()[3]
        mode = "fast" if row["uncapped"] else "normal"
        scale = str(row.get("scale", 2)) + "x"
        sync = "on" if row.get("vsync", True) else "off"
        groups[row["case"], mode, scale, sync, row["driver"], cache].append(row)

if not groups:
    raise SystemExit("No records")
print("case mode scale vsync driver cache runs | median ready present (s) | fields/s [min,max] | p50 p95 p99 (ms) | sampled RSS (MiB)")
for keys, records in sorted(groups.items()):
    rates = [r["vi_per_s"] for r in records]
    seconds = [median(r["times"][stage] for r in records) for stage in ("ready", "present")]
    intervals = [median(r["intervals_ms"][i] for r in records) for i in range(3)]
    memory = median(r["peak_sample_kib"] / 1024 for r in records)
    print(*keys, len(records), "|", *seconds, "|", median(rates), [min(rates), max(rates)],
          "|", *intervals, "|", round(memory, 1))
