"""Measure local PhysioNet releases. Never download or print record names."""

import argparse
import json
import subprocess
from pathlib import Path

SETS = [
    "auricle",
    "ephnogram",
    "wrist",
    "ltafdb",
    "sleep-accel",
    "pulse-transit-time-ppg",
]


def select(root, name, count):
    if name == "sleep-accel":
        return [
            (p, 1, 1)
            for p in sorted((root / "motion").glob("*_acceleration.txt"))[:count]
        ]
    records = []
    for h in sorted(root.rglob("*.hea")):
        if any(part in ("MAT", "CSV") for part in h.relative_to(root).parts):
            continue
        lines = h.read_text().splitlines()
        ch = int(lines[0].split()[1])
        fmt = {l.split()[1] for l in lines[1 : ch + 1]}
        if fmt == {"212"} and ch % 2 == 0:
            width, ch = 3, ch // 2
        elif fmt in ({"16"}, {"32"}):
            width = int(fmt.pop()) // 8
        else:
            raise ValueError("unsupported header")
        records.append((h.with_suffix(".dat"), width, ch))
        if len(records) == count:
            break
    return records


def measure(binary, root, name, count):
    files = select(root, name, count)
    if len(files) != count:
        raise ValueError("incomplete dataset")
    orig = compressed = baseline = 0
    for p, w, c in files:

        def codec(args, raw):
            return subprocess.run(
                [binary, *args], input=raw, stdout=subprocess.PIPE, check=True
            ).stdout

        if p.exists():
            raw = p.read_bytes()
        else:
            raw = codec(["unpack"], Path(str(p) + ".bps").read_bytes())
        out = codec(["pack", str(w), str(c)], raw)
        if codec(["unpack"], out) != raw:
            raise ValueError("round trip")
        z = subprocess.run(
            ["zstd", "-q", "-3", "--no-check", "-c", "--stream-size=" + str(len(raw))],
            input=raw,
            stdout=subprocess.PIPE,
            check=True,
        ).stdout
        orig += len(raw)
        compressed += len(out)
        baseline += len(z)
    return dict(dataset=name, files=count, original=orig, zstd=baseline, bps=compressed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", choices=SETS)
    parser.add_argument("root", type=Path)
    parser.add_argument("--binary", default="target/release/biosignal-codec")
    parser.add_argument("--count", type=int, default=3)
    args = parser.parse_args()
    if args.count < 1:
        parser.error("count must be positive")
    print(json.dumps(measure(args.binary, args.root, args.dataset, args.count)))
