"""Generate README charts from the local release binary and aggregate measurements."""

import json
from pathlib import Path
import struct
import subprocess
import numpy as np
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

root = Path(__file__).resolve().parents[1]
navy = "#102545"
teal = "#00786e"
blue = "#4158b7"
red = "#c73e34"
muted = "#465b73"
grid = "#d9e3ed"
bg = "#f6f9fc"
plt.rcParams.update(
    {
        "font.family": "DejaVu Sans",
        "font.size": 12,
        "text.color": navy,
        "xtick.color": muted,
        "ytick.color": muted,
        "axes.spines.top": False,
        "axes.spines.right": False,
        "axes.spines.left": False,
        "axes.edgecolor": grid,
        "axes.facecolor": bg,
        "figure.facecolor": bg,
        "axes.axisbelow": True,
    }
)


def panel(num, title, subtitle):
    fig = plt.figure(figsize=(12, 6.6))

    def text(x, y, s, c=navy, size=13, bold=False, **kw):
        fig.text(
            x, y, s, color=c, fontsize=size, weight="bold" if bold else "normal", **kw
        )

    text(0.055, 0.923, "BIOSIGNAL CODEC     /     " + num, teal, 11, True)
    text(0.055, 0.832, title, navy, 25, True)
    text(0.055, 0.769, subtitle, muted, 13)
    return fig, text


def save(fig, name):
    fig.savefig(root / "docs" / (name + ".png"), dpi=160)
    plt.close(fig)


def cli(raw, *args):
    return subprocess.run(
        [root / "target/release/biosignal-codec", *args],
        input=raw,
        stdout=subprocess.PIPE,
        check=True,
    ).stdout


fs = 4096
t = np.arange(fs * 8) / fs
phase = (t % 0.8) - 0.32
x = 750 * np.sin(2 * np.pi * t * 0.33)
for pos, width, height in [
    (-0.15, 0.025, 1300),
    (-0.025, 0.009, -2200),
    (0, 0.012, 16000),
    (0.026, 0.01, -4200),
    (0.22, 0.047, 3400),
]:
    x += height * np.exp(-0.5 * ((phase - pos) / width) ** 2)
x = np.rint(x).astype("<i2")
src = cli(x.tobytes(), "pack", "2", "1")
blob = cli(src, "convert-i16", "0.5")
y = np.frombuffer(cli(blob, "unpack"), "<i2").astype(float)
assert len(y) == len(x) and blob[47] == 3
spacing, step = struct.unpack_from("<HH", blob, 48)
assert spacing > 1
err = y - x
rms = np.mean(err**2) ** 0.5
sd = x.std()
pct = 100 * rms / sd
assert 0 < pct <= 0.5 and np.abs(err).max() <= 0.02 * sd
fig, txt = panel(
    "01    /    ENCODING",
    "How fewer samples can describe a curve",
    "Synthetic ECG-like waveform   ·   One 8-second block   ·   4,096 samples/s   ·   0.5% error limit",
)
for i, (title, color, body) in enumerate(
    [
        ("01    Read the samples", navy, f"{len(x):,} signed 16-bit integers"),
        ("02    Test a linear spline", blue, f"One knot every {spacing} samples"),
        (
            "03    Keep the smaller fit",
            teal,
            f"{len(blob):,} bytes vs. {len(src):,} lossless",
        ),
    ]
):
    left = [0.055, 0.375, 0.697][i]
    txt(left, 0.661, title, color, 14, True)
    txt(left, 0.605, body, muted, 12)
ax = fig.add_axes([0.09, 0.202, 0.86, 0.325])
idx = np.arange(0, len(x), spacing)
center = round(0.32 * fs / spacing) * spacing
sel = np.arange(center - 4 * spacing, center + 4 * spacing + 1)
ms = (np.arange(len(x)) - center) * 1000 / fs
ax.plot(ms[sel], y[sel], lw=2.3, color=blue, label="Linear reconstruction")
ax.scatter(
    ms[sel],
    x[sel],
    s=22,
    facecolor=bg,
    edgecolor=navy,
    label="Original samples",
    zorder=3,
)
idx = np.intersect1d(idx, sel)
ax.scatter(
    ms[idx], y[idx], s=90, color=teal, edgecolor="white", label="Stored knots", zorder=4
)
ax.grid(axis="y", color=grid)
ax.legend(
    ncol=3, loc="lower center", bbox_to_anchor=(0.5, -0.40), frameon=False, fontsize=11
)
txt(0.09, 0.55, "Amplitude in counts", muted, 10)
txt(0.95, 0.55, "Time from center (ms)", muted, 10, ha="right")
txt(
    0.055,
    0.038,
    "The encoder also tries rounding and exact coding. Only candidates within the error budget qualify.",
    muted,
    11,
)
save(fig, "01-spline")

fig, txt = panel(
    "02    /    VERIFICATION",
    "What does a 0.5% error limit mean?",
    "Same synthetic block   ·   The plot shows one beat. The calculation uses all eight seconds.",
)
for i, (v, c, unit) in enumerate([(x, navy, "Signal"), (err, red, "Difference")]):
    ax = fig.add_axes([0.135, 0.495 - 0.25 * i, 0.805, 0.184])
    sl = t < 0.8
    ax.plot(t[sl] * 1000, v[sl], color=c, lw=1.6 if not i else 1)
    if i == 0:
        ax.plot(t[sl] * 1000, y[sl], ls="--", color=teal, lw=2)
        ax.text(
            0.65,
            0.8,
            "Original  /  reconstructed",
            transform=ax.transAxes,
            color=teal,
            fontsize=11,
        )
        ax.set_xticks([])
    else:
        ax.set_xlabel("Time (ms)", color=muted, fontsize=10)
    ax.set_ylabel(unit + "\n(counts)", fontsize=11, color=c)
    ax.set_xlim(0, 800)
    ax.grid(axis="y", color=grid)
txt(
    0.055,
    0.088,
    f"100 × RMS difference / original standard deviation  =  100 × {rms:.3f} / {sd:.2f}  =  {pct:.3f}%",
    teal,
    15,
    True,
)
txt(
    0.055,
    0.032,
    "Each channel is checked separately in every block. The waveform error does not measure clinical accuracy.",
    muted,
    11,
)
save(fig, "02-error")

rows = [
    json.loads(s) for s in (root / "benchmarks/lossy.jsonl").read_text().splitlines()
]
rows = sorted(
    [r for r in rows if r["group"] == "all"], key=lambda r: r["bpl"] / r["bps"]
)
fig, txt = panel(
    "03    /    BENCHMARK",
    "How much space does bounded loss save?",
    "Nine complete waveform files   ·   Three per dataset   ·   1% limit for this benchmark",
)
for i, r in enumerate(rows):
    ratio = r["bpl"] / r["bps"]
    y0 = 0.577 - 0.163 * i
    txt(
        0.055,
        y0 + 0.037,
        {"ltaf": "Long Term AF", "wrist": "Wrist exercise", "ephnogram": "EPHNOGRAM"}[
            r["dataset"]
        ],
        navy,
        14,
        True,
    )
    txt(0.055, y0 - 0.01, f"{r['bps'] / 1e6:.2f} → {r['bpl'] / 1e6:.2f} MB", muted, 11)
    ax = fig.add_axes([0.286, y0, 0.484, 0.068])
    ax.set_axis_off()
    ax.axvspan(0, 1, color="#dce5ef")
    ax.axvspan(0, ratio, color=teal)
    ax.set_xlim(0, 1)
    txt(0.793, y0 + 0.018, f"{100 * (1 - ratio):.1f}% saved", teal, 15, True)
txt(0.286, 0.687, "Bounded-loss size", teal, 11, True)
txt(0.77, 0.687, "Lossless size = 100%", muted, 11, ha="right")
bps, bpl = [sum(r[k] for r in rows) for k in ("bps", "bpl")]
txt(
    0.055,
    0.122,
    f"Total    {bps / 1e6:.2f} MB  →  {bpl / 1e6:.2f} MB      /      {100 * (1 - bpl / bps):.1f}% smaller",
    navy,
    19,
    True,
)
txt(
    0.055,
    0.052,
    "Savings are relative to the lossless archive for each dataset. The total is weighted by file size.",
    muted,
    11,
)
save(fig, "03-benchmark")
print(spacing, step, pct, len(src), len(blob))

fig, txt = panel(
    "00    /    LOSSLESS",
    "Why store changes between samples?",
    "One channel   ·   Signed 16-bit integers   ·   The starting value for the first difference is zero.",
)
values = np.array([1200, 1203, 1201, 1202, 1202, 1205, 1204, 1206])
delta = np.diff(values, prepend=0)
codes = (delta << 1) ^ (delta >> 63)
assert np.array_equal(np.cumsum((codes >> 1) ^ -(codes & 1)), values)
rows = [
    ("Samples", values, navy),
    ("Differences", delta, blue),
    ("Zigzag codes", codes, blue),
    ("Low bytes", codes & 255, teal),
    ("High bytes", codes >> 8, teal),
]
for i, (label, vals, color) in enumerate(rows):
    y0 = 0.644 - i * 0.096
    txt(0.055, y0, label, color, 14, True)
    for j, val in enumerate(vals):
        txt(
            0.272 + j * 0.089,
            y0,
            str(val),
            color,
            14,
            True,
            ha="center",
            bbox=dict(
                boxstyle="round,pad=.34",
                facecolor="#e0f1ee" if i == 4 and j > 0 else "#e7edf5",
                edgecolor="none",
            ),
        )
txt(
    0.055,
    0.144,
    "Repeated high bytes give Zstandard a simpler pattern to compress.",
    navy,
    16,
    True,
)
txt(
    0.055,
    0.065,
    "Each block uses the smallest of raw bytes, compressed bytes, or compressed differences. All three are reversible.",
    muted,
    11,
)
save(fig, "00-lossless")
