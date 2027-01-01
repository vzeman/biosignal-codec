"""Recompute EEG summary tables and plot from checked-in benchmark results."""

import json
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

root = Path(__file__).resolve().parents[1]
names = {
    "reference": "Old BPS1",
    "default": "BPS1",
    "small": "64 KiB BPS1",
    "medium": "256 KiB BPS1",
    "split": "Split BPS1",
    "archive": "BPX1",
    "extended": "64 KiB BPX1",
    "dense": "Dense BPX1",
    "lossy": "BPL1 1%",
    "adaptive": "Adaptive 1%",
}
records = {
    line.split()[1]
    for line in (root / "benchmarks/eeg.sha256").read_text().splitlines()
}


def load(suffix, modes):
    rows = [
        json.loads(line)
        for line in (root / f"benchmarks/eeg{suffix}.jsonl").read_text().splitlines()
    ]
    result = {}
    for mode in modes:
        group = [r for r in rows if r["mode"] == mode]
        assert len(group) == len(records) and {r["record"] for r in group} == records
        result[mode] = group
    return result


if __name__ == "__main__":
    data = load("", names)
    print(
        "| Profile | MB | Encode s | Open ms | Indexed ms | 0.2 s single | 0.2 s batch | 4 s single | 4 s batch |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    times = {}
    for mode, label in names.items():
        group = data[mode]
        stored = sum(x["stored"] for x in group)
        enc = sum(x["encode_ms"] for x in group)
        vals = [
            sum(x[k].get(field, 0) for x in group)
            for k, field in [
                ("epoch", "open_ms"),
                ("epoch", "lazy_ms"),
                ("short", "single_ms"),
                ("short", "batch_ms"),
                ("epoch", "single_ms"),
                ("epoch", "batch_ms"),
            ]
        ]
        times[mode] = vals
        print(
            f"| {label} | {stored / 1e6:.3f} | {enc / 1000:.2f} |",
            *(f"{v:.1f} |" if v else "— |" for v in vals),
        )
    print()
    print("| Derivative | Base MB | Total MB |")
    print("|---|---:|---:|")
    for mode, group in load("_layers", ["adaptive", "curve", "lift", "band"]).items():
        print(
            f"| {mode.title()} | {sum(r['base'] for r in group) / 1e6:.3f} | {sum(r['total'] for r in group) / 1e6:.3f} |"
        )
    print()
    print(
        "| Mode | Stored MB | RMS µV | Peak µV | Channel windows above 1% | Worst window | Largest band change |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|")
    for mode, group in load("_fidelity", ["standard", "adaptive", "float"]).items():
        rms = (sum(x["sse"] for x in group) / sum(x["n"] for x in group)) ** 0.5
        print(
            f"| {mode.title()} | {sum(x['stored'] for x in group) / 1e6:.3f} | {rms:.3f} | {max(x['peak_uv'] for x in group):.3f} | {sum(x['over_one'] for x in group):,} | {max(x['worst_window_pct'] for x in group):.2f}% | {max(abs(v) for x in group for v in x['band_change_pct'].values()):.3f}% |"
        )

    fig, axes = plt.subplots(1, 2, figsize=(11, 4.4), facecolor="#f6f9fc")
    fig.subplots_adjust(left=0.215, right=0.97, top=0.68, bottom=0.07, wspace=0.10)
    fig.text(
        0.04,
        0.865,
        "Reading 1,152 random windows of 64-channel EEG",
        size=19,
        weight="bold",
        color="#102545",
    )
    fig.text(
        0.04,
        0.775,
        "Total milliseconds across nine recordings   /   lower is faster   /   startup excluded",
        size=12,
        color="#465b73",
    )
    labels = [
        "Old reader",
        "Current reader",
        "64 KiB blocks",
        "Batch · 1 MiB blocks",
        "Batch · 64 KiB blocks",
    ]
    for j, ax in enumerate(axes):
        vals = [
            times[key][2 + 2 * j + batch]
            for key, batch in [
                ("reference", 0),
                ("default", 0),
                ("small", 0),
                ("default", 1),
                ("small", 1),
            ]
        ]
        bars = ax.barh(
            range(5),
            vals,
            color=["#64748b", "#4158b7", "#4158b7", "#00786e", "#00786e"],
            height=0.65,
        )
        ax.set_facecolor("#f6f9fc")
        ax.set_yticks(range(5), labels if j == 0 else [""] * 5)
        ax.set_xticks([])
        ax.spines[:].set_visible(False)
        ax.tick_params(length=0, labelsize=11)
        ax.set_xlim(0, max(v[4] for v in times.values()) * 1.25)
        ax.bar_label(bars, fmt="%.0f", padding=5, fontsize=11)
        ax.invert_yaxis()
        ax.set_title(
            ["0.2 seconds · 4 KiB", "4 seconds · 80 KiB"][j],
            loc="left",
            weight="bold",
            color="#102545",
        )
    fig.savefig(root / "docs/options/eeg.png", dpi=150)
