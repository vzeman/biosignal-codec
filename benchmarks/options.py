"""Rebuild the options guide figures with NumPy, SciPy and Matplotlib."""

from pathlib import Path

import matplotlib
import numpy as np
from scipy.signal import resample_poly

matplotlib.use("Agg")
import matplotlib.pyplot as plt

root = Path(__file__).resolve().parents[1]
out = root / "docs" / "options"
out.mkdir(exist_ok=True)
navy, teal, blue, red, grey = "#102545", "#00786e", "#4158b7", "#bd402e", "#465b73"
plt.rcParams.update(
    {
        "font.size": 12,
        "text.color": navy,
        "xtick.color": grey,
        "ytick.color": grey,
        "axes.spines.top": False,
        "axes.spines.right": False,
        "axes.edgecolor": "#c4d2e0",
        "figure.facecolor": "#f6f9fc",
        "axes.facecolor": "#f6f9fc",
        "axes.axisbelow": True,
    }
)


def panel(title, sub, n=1):
    fig, axes = plt.subplots(1, n, figsize=(11, 3.65))
    fig.subplots_adjust(left=0.085, right=0.965, bottom=0.18, top=0.70, wspace=0.28)
    fig.text(0.05, 0.86, title, fontsize=20, weight="bold")
    fig.text(0.05, 0.765, sub, color=grey)
    return axes


def save(name):
    plt.savefig(out / (name + ".png"), dpi=150)
    plt.close()


a = panel(
    "Read the same batch in file order",
    "Letters identify blocks. A one-block cache only helps on consecutive hits.",
)
a.axis("off")
for y, label, order in [(0.72, "7 decodes", "ACBABCA"), (0.25, "3 decodes", "AAABBCC")]:
    a.text(0.01, y, label, transform=a.transAxes, va="center", weight="bold")
    for j, k in enumerate(order):
        a.text(
            0.23 + j * 0.113,
            y,
            k,
            transform=a.transAxes,
            ha="center",
            va="center",
            bbox=dict(
                boxstyle="round,pad=.65", fc=dict(A=blue, B=teal, C=navy)[k], ec="none"
            ),
            color="white",
            weight="bold",
        )
save("batch")

rows = np.genfromtxt(root / "benchmarks/training.csv", delimiter=",", names=True)
a, b = panel(
    "Smaller blocks reduce work per random window",
    "Measured on synthetic data   /   256 reads of 16 KiB each   /   lower is better",
    2,
)
for ax, fields, labels in [
    (a, ["random_ms", "sorted_ms"], ["Random · ms", "Sorted · ms"]),
    (b, ["bps_bytes"], ["BPS1 · MB"]),
]:
    for j, field in enumerate(fields):
        v = rows[field] / (1e6 if ax is b else 1)
        bars = ax.bar(
            np.arange(3) + j * 0.34, v, 0.34, color=[blue, teal][j], label=labels[j]
        )
        ax.bar_label(bars, fmt="%.2f" if ax is b else "%.0f", fontsize=10)
    ax.set_xticks(
        np.arange(3) + (0.17 if ax is a else 0), ["1 MiB", "256 KiB", "64 KiB"]
    )
    ax.set_ylim(0, ax.get_ylim()[1] * 1.33)
    ax.legend(loc="upper center", ncol=2, frameon=False, fontsize=10)
save("blocks")


def flow(name, title, sub, lines):
    a = panel(title, sub)
    a.axis("off")
    for y, row in zip([0.73, 0.24], lines):
        for j, label in enumerate(row):
            x = 0.15 + 0.35 * j
            if j:
                a.annotate(
                    "",
                    (x - 0.145, y),
                    (x - 0.205, y),
                    xycoords="axes fraction",
                    arrowprops=dict(arrowstyle="->", color=grey, lw=2),
                )
            a.text(
                x,
                y,
                label,
                transform=a.transAxes,
                ha="center",
                va="center",
                weight="bold",
                fontsize=11,
                color=[blue, teal][int(y < 0.5)],
                bbox=dict(
                    boxstyle="round,pad=.6",
                    ec="none",
                    fc=["#e4e9fe", "#d5f2ee"][int(y < 0.5)],
                ),
            )
    save(name)


flow(
    "index",
    "Verify once, reuse the block map",
    "A trusted manifest must bind the index to the intended recording.",
    [
        ["First scan", "Verify whole stream", "Save block digests"],
        ["Later worker", "Check trusted index", "Verify touched blocks"],
    ],
)
flow(
    "decode",
    "Decode into reusable buffers",
    "Example for method 2   /   keep the reference path for unusual layouts",
    [
        ["Zstd payload", "Byte planes", "Undo zigzag"],
        ["Signed deltas", "Prefix sum by channel", "Write batch slices"],
    ],
)
x = np.arange(120)
y = 100 + 2 * x + 80 * np.exp(-(((x - 60) / 4) ** 2))
a = panel(
    "Spend more knots on the transient",
    "Illustrative piecewise linear fit   /   circles mark stored values",
)
k = np.array([0, 49, 53, 56, 58, 60, 62, 64, 67, 71, 119])
a.plot(x, y, lw=4, color=blue, label="Source")
a.plot(k, y[k], "o--", color=teal, label="Variable spacing")
a.plot(
    x,
    np.interp(x, [0, 48, 72, 119], y[[0, 48, 72, 119]]),
    ":",
    color=red,
    label="Coarse fit",
)
a.legend(frameon=False, fontsize=10)
a.set_xlabel("Frame")
save("knots")

a, b = panel(
    "A ramp becomes a constant, then zeros",
    "Integer example   /   predictors start from zero in each block",
    2,
)
v = 3 * np.arange(1, 10)
a.plot(v, "o-", color=blue, label="Samples")
a.plot(np.diff(v, prepend=0), "o-", color=teal, label="First difference")
b.bar(
    range(len(v)),
    np.diff(v, n=2, prepend=[0, 0]),
    color=blue,
    label="Second difference",
)
for ax in [a, b]:
    ax.legend(frameon=False, fontsize=10)
    ax.set_xlabel("Frame")
save("predict")

flow(
    "residual",
    "Represent a curve and its exact correction",
    "One integer example   /   the correction may cost more than direct coding",
    [
        ["Source  10  15  16  19", "Line  10  13  16  19", "Error  0  2  0  0"],
        ["Line  10  13  16  19", "Add  0  2  0  0", "Exact  10  15  16  19"],
    ],
)
flow(
    "packing",
    "Pack small residuals together",
    "Unsigned codes after zigzag   /   count headers and exception positions too",
    [
        ["Codes  1  2  0  3", "2 bits each", "01  10  00  11"],
        ["Codes  1  2  9  3", "2 bits + exception", "Index 2 holds 9"],
    ],
)
flow(
    "float",
    "Two different goals for float32",
    "Hexadecimal words   /   XOR can be undone exactly, rounding can merge values",
    [
        ["1.0 and 1.125", "3f800000   3f900000", "XOR  00100000"],
        ["1.0 and 1.125", "Round to step 0.5", "1.0 and 1.0"],
    ],
)
t = np.arange(2048) / 512
s = np.sin(2 * np.pi * 10 * t) + 0.5 * np.sin(2 * np.pi * 110 * t)
a, b = panel(
    "Filter before reducing the sample rate",
    "Synthetic 512 Hz input → 128 Hz output   /   110 Hz folds to 18 Hz if samples are simply skipped",
    2,
)
for ax, v, label, color in [
    (a, s[::4], "Skip samples", red),
    (b, resample_poly(s, 1, 4), "Low-pass then decimate", teal),
]:
    ax.plot(
        np.fft.rfftfreq(len(v), 1 / 128),
        2 * abs(np.fft.rfft(v)) / len(v),
        color=color,
        label=label,
    )
    ax.set(xlim=(0, 40), ylim=(0, 1.1), xlabel="Frequency (Hz)")
    ax.legend(frameon=False, fontsize=10)
save("filter")
flow(
    "migration",
    "Keep a verified route back to the source",
    "A lossy input can recover only its existing reconstruction.",
    [
        ["BPS1 source", "Exact repack", "Match original bytes"],
        ["BPL1 or BPF1", "Freeze decoded bytes", "Retain loss history"],
    ],
)
