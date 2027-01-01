"""Summarize the per-record paired EEG timings. Input defaults to eeg_advanced.csv."""

import csv
import sys
from pathlib import Path

path = (
    Path(sys.argv[1])
    if len(sys.argv) > 1
    else Path(__file__).with_name("eeg_advanced.csv")
)
with path.open() as f:
    rows = list(csv.DictReader(f))
records = {
    Path(line.split()[1]).stem
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines()
}
for cap in [1048576, 65536]:
    print(f"### {cap // 1024:,} KiB blocks\n")
    print(
        "| Mode | Bytes | Saved vs tuned | Encode MB/s | Decode MB/s | Batch ms | Selected methods (tag × blocks) |"
    )
    print("|---|---:|---:|---:|---:|---:|---|")
    for mode in [
        "Tuned",
        "Window",
        "Ordered",
        "Global",
        "Joint",
        "Wavelet",
        "Ans",
        "JointAns",
    ]:
        group = [r for r in rows if r["mode"] == mode and int(r["cap"]) == cap]
        if len(group) != len(records) or {r["record"] for r in group} != records:
            raise ValueError(f"Incomplete group {mode} {cap}")

        def total(key, group=group):
            return sum(int(r[key]) for r in group)

        if mode == "Tuned":
            base = total("stored")
        tags = {str(t): total(f"m{t}") for t in (7, 8, 9, 11, 15, 16)}
        tags["0–2"] = total("blocks") - sum(tags.values())
        methods = ", ".join(f"{t} × {count}" for t, count in tags.items() if count)
        print(
            f"| {mode} | {total('stored'):,} | {100 * (1 - total('stored') / base):.2f}% | {total('raw') / total('encode_us'):.1f} | {total('raw') / total('decode_us'):.1f} | {total('batch_us') / 1000:.1f} | {methods} |"
        )
    print()
