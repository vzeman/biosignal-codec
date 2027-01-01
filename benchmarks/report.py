"""Generate the real-record chart and print Markdown rows for docs/training.md."""

import json
from pathlib import Path
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

root = Path(__file__).resolve().parents[1]
rows = [
    json.loads(line)
    for line in (root / "benchmarks/real.jsonl").read_text().splitlines()
]
labels = {
    "reference": "Old BPS1",
    "default": "BPS1",
    "small": "BPS1 64 KiB",
    "split": "Split BPS1",
    "archive": "BPX1",
    "extended": "BPX1 64 KiB",
    "dense": "Dense BPX1",
    "lossy": "BPL1 1%",
    "adaptive": "Adaptive 1%",
}
stats = {}
for key, label in labels.items():
    group = [r for r in rows if r["mode"] == key]
    assert len(group) == len(set(r["record"] for r in group)) == 3
    vals = {
        k: sum(r[k] for r in group)
        for k in group[0]
        if k.endswith("_ms") or k == "stored"
    }
    stats[key] = vals
    print(
        f"| {label} | {vals['stored'] / 1e6:.3f} | {vals['encode_ms'] / 1000:.2f} |",
        *(
            f"{vals[k]:.1f} |" if k in vals else "— |"
            for k in ("open_ms", "lazy_ms", "single_ms", "batch_ms")
        ),
    )

fig, axes = plt.subplots(1, 2, figsize=(11, 4.6), facecolor="#f6f9fc")
fig.subplots_adjust(left=0.16, right=0.97, top=0.75, bottom=0.08, wspace=0.13)
fig.text(
    0.04,
    0.88,
    "384 random windows across three PhysioNet recordings",
    size=19,
    weight="bold",
    color="#102545",
)
fig.text(
    0.04,
    0.80,
    "128 reads per recording   /   4 KiB per read   /   single requests, startup excluded",
    size=12,
    color="#465b73",
)
for j, (ax, field, title, scale) in enumerate(
    zip(axes, ["stored", "single_ms"], ["Stored MB", "Read time in ms"], [1e6, 1])
):
    vals = [stats[k][field] / scale for k in labels]
    ax.set_facecolor("#f6f9fc")
    bars = ax.barh(
        range(len(labels)),
        vals,
        color=[
            "#00786e"
            if k == "small"
            else "#a35824"
            if k in ("lossy", "adaptive")
            else "#4158b7"
            for k in labels
        ],
    )
    ax.set_yticks(
        range(len(labels)), list(labels.values()) if not j else [""] * len(labels)
    )
    ax.set_xticks([])
    ax.tick_params(length=0)
    ax.spines[:].set_visible(False)
    ax.set_xlim(0, max(vals) * 1.23)
    ax.bar_label(bars, fmt="%.2f" if not j else "%.0f", padding=4)
    ax.invert_yaxis()
    ax.set_title(title, loc="left", weight="bold", color="#102545")
fig.savefig(root / "docs/options/real.png", dpi=150)
