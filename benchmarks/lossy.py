"""Measure paired file sizes and independently check decoded i16 samples."""

import argparse
import json
import struct
import subprocess
from pathlib import Path

import numpy as np


def codec(*args, raw):
    return subprocess.run(
        [binary, *map(str, args)], input=raw, stdout=subprocess.PIPE, check=True
    ).stdout


def counts(blob, channels):
    offset = 39
    modes = [0, 0, 0]
    while True:
        n = int.from_bytes(blob[offset : offset + 4], "little")
        if not n:
            return modes
        _, m, tag = struct.unpack_from("<IIB", blob, offset)
        offset += 9
        end = offset + m
        if tag == 3:
            for _ in range(channels):
                spacing, step, length = struct.unpack_from("<HHI", blob, offset)
                modes[2 if spacing > 1 else int(step > 1)] += 1
                offset += 8 + length
            if end != offset:
                raise ValueError("payload")
        else:
            modes[0] += channels
        offset = end


def check(raw, out, ch, limit):
    x = np.frombuffer(raw, "<i2").reshape(-1, ch)
    y = np.frombuffer(out, "<i2").reshape(x.shape)
    block = 1048576 // (2 * ch)
    worst = peak = 0
    for i in range(0, len(x), block):
        a = x[i : i + block].astype(float)
        e = a - y[i : i + block]
        valid = a != -32768
        if not np.array_equal(valid, y[i : i + block] != -32768):
            raise ValueError("missing samples")
        count = valid.sum(axis=0).clip(1)
        avg = (a * valid).sum(axis=0) / count
        sd = np.sqrt((((a - avg) * valid) ** 2).sum(axis=0) / count)
        rms = np.sqrt((e**2).sum(axis=0) / count)
        peaks = np.abs(e).max(axis=0)
        if np.any(rms > sd * limit / 100 + 1e-10) or np.any(
            peaks > 4 * sd * limit / 100 + 1e-10
        ):
            raise ValueError("distortion")

        worst = max(worst, float((100 * rms / np.where(sd, sd, 1)).max()))
        peak = max(peak, int(peaks.max()))
    return worst, peak


def measure(folder, name, limit):
    paths = sorted(folder.rglob("*.hea"))[:3]
    if len(paths) != 3:
        raise ValueError("missing records")
    groups = {"all": None}
    if name == "ephnogram":
        groups.update(ecg=[0], pcg=[1])
    if name == "wrist":
        groups.update(ecg=[0], ppg=[1], gyro=[2, 3, 4], accel=[5, 6, 7])
    rows = {}
    for path in paths:
        h = path.read_text().splitlines()
        ch = int(h[0].split()[1])
        if any(line.split()[1] != "16" for line in h[1 : ch + 1]):
            raise ValueError("layout")
        p = path.with_suffix(".dat")
        data = (
            p.read_bytes()
            if p.exists()
            else codec("unpack", raw=Path(str(p) + ".bps").read_bytes())
        )
        if len(data) != int(h[0].split()[3]) * 2 * ch:
            raise ValueError("length")
        for group, idx in groups.items():
            raw = (
                data
                if idx is None
                else np.frombuffer(data, "<i2").reshape(-1, ch)[:, idx].tobytes()
            )
            width = ch if idx is None else len(idx)
            lossless = codec("pack", 2, width, raw=raw)
            if codec("unpack", raw=lossless) != raw:
                raise ValueError("lossless")
            lossy = codec("pack-lossy-i16", width, limit, raw=raw)
            quant = codec("quantize-i16", width, limit, raw=raw)
            check(raw, codec("unpack-lossy", raw=quant), width, limit)
            if len(lossy) > len(quant):
                raise ValueError("regression")
            worst, peak = check(raw, codec("unpack-lossy", raw=lossy), width, limit)
            r = rows.setdefault(
                group,
                {
                    "dataset": name,
                    "group": group,
                    "files": 0,
                    "limit": limit,
                    "raw": 0,
                    "bps": 0,
                    "quant": 0,
                    "bpl": 0,
                    "worst_percent": 0,
                    "peak_counts": 0,
                    "modes": [0, 0, 0],
                },
            )
            r["files"] += 1
            r["raw"] += len(raw)
            r["bps"] += len(lossless)
            r["bpl"] += len(lossy)
            r["quant"] += len(quant)
            r["worst_percent"] = max(r["worst_percent"], worst)
            r["peak_counts"] = max(r["peak_counts"], peak)
            r["modes"] = [
                a + b for a, b in zip(r["modes"], counts(lossy, width), strict=True)
            ]
    for r in rows.values():
        print(json.dumps(r), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--loss", type=float, default=1)
    parser.add_argument("--binary", default="target/release/biosignal-codec")
    args = parser.parse_args()
    binary = args.binary
    for name in ("wrist", "ltaf", "ephnogram"):
        measure(args.root / name, name, args.loss)
