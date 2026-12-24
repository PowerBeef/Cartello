"""Compare local JSONL runs at the same field, format and resolution. No ROM names."""
import argparse
import json
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("path", type=Path)
args = parser.parse_args()
groups = {}
for line in args.path.read_text().splitlines():
    row = json.loads(line)
    group = groups.setdefault((row["case"], row["run"]), {})
    if row["driver"] in group:
        raise SystemExit("Duplicate driver for one case and run")
    group[row["driver"]] = row
failed = 0
totals = {"vi": 0, "final": 0}
for (case, iteration), pair in groups.items():
    if set(pair) != {"moltenvk", "kosmickrisp"} or any("error" in r for r in pair.values()):
        print(case, iteration, "missing or failed driver", [r.get("error") for r in pair.values()])
        failed += 1
        continue
    count = []
    limits = {(r.get("warmup", 0), r.get("requested_fields", r["fields"]-1)) for r in pair.values()}
    if len(limits) != 1:
        print(case, iteration, "inconsistent sampling windows")
        failed += 1
        continue
    start, length = limits.pop()
    for stage in totals:
        streams = []
        for row in pair.values():
            streams.append({idx: (size, fmt, lit, digest)
                            for idx, size, fmt, lit, digest in row["images"].get(stage, [])
                            if start <= idx < start + length})
        a, b = streams
        keys = set(a) | set(b)
        differences = [i for i in sorted(keys) if a.get(i) != b.get(i)]
        if differences or not keys:
            print(case, iteration, stage, "differing fields", differences or "no samples")
            failed += 1
        count.append(len(keys) - len(differences))
        totals[stage] += count[-1]
    print(case, iteration, "matching VI / final samples", *count)
print("Total matches", totals, "failed comparisons", failed)
if not groups or failed:
    raise SystemExit(1)
