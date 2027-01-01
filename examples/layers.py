"""Offline training derivatives and optional exact corrections for raw i16 frames."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess

import numpy as np


def sha(data):
    return hashlib.sha256(data).hexdigest()


def codec(data, *args):
    return subprocess.check_output(["biosignal-codec", *map(str, args)], input=data)


def interpolate(knots, frames):
    # Integer arithmetic shared by encoder and decoder. Ties round upward.
    result = np.empty((frames, knots.shape[1] - 1), dtype="<i2")
    positions = np.cumsum(knots[:, 0].astype(np.uint16), dtype=np.int64)
    if (
        positions[0] != 0
        or positions[-1] != frames - 1
        or np.any(np.diff(positions) <= 0)
    ):
        raise ValueError("invalid knot positions")
    result[-1] = knots[-1, 1:]
    for start in range(0, frames - 1, 262144):
        t = np.arange(start, min(start + 262144, frames - 1))
        i = np.searchsorted(positions, t, side="right") - 1
        length = (positions[i + 1] - positions[i])[:, None]
        offset = (t - positions[i])[:, None]
        result[t] = (
            knots[i, 1:] * (length - offset) + knots[i + 1, 1:] * offset + length // 2
        ) // length
    return result


def curves(x, tolerance):
    # Start with every sample. Remove alternate interior knots when the
    # replacement line passes the peak bound at every original sample.
    active = np.ones(len(x), bool)
    for spacing in (2, 4, 8, 16, 32, 64, 128, 256):
        start = np.arange(0, len(x) - spacing, spacing)
        for group in np.array_split(start, 1 + len(start) * spacing // 262144):
            if not len(group):
                continue
            t = np.arange(1, spacing)
            mid = group + spacing // 2
            indices = group[:, None] + t
            eligible = active[indices].sum(axis=1) == 1
            pred = (
                x[group, None, :] * (spacing - t[:, None])
                + x[group + spacing, None, :] * t[:, None]
                + spacing // 2
            ) // spacing
            ok = np.abs(pred - x[indices]).max(axis=(1, 2)) <= tolerance
            active[mid[eligible & ok]] = False
    idx = np.flatnonzero(active)
    return np.column_stack((np.diff(idx, prepend=0), x[idx])).astype("<i2")


def derive(
    raw,
    channels,
    mode,
    *,
    rate=None,
    low=0,
    high=None,
    factor=1,
    tolerance=2,
    percent="1",
    exact=True,
):
    x = np.frombuffer(raw, "<i2").reshape(-1, channels)
    if not len(x) or not 1 <= channels <= 255:
        raise ValueError("expected complete nonempty frames")
    if mode != "adaptive" and np.any(x == -32768):
        raise ValueError("split missing runs before filtering or fitting")
    meta = dict(version=1, mode=mode, channels=channels, frames=len(x), source=sha(raw))
    if mode == "adaptive":
        blob = codec(raw, "pack-adaptive", channels, percent, 262144)
        meta["percent"] = percent
    elif mode == "lift":
        if len(x) < 2:
            raise ValueError("lifting requires two or more frames")
        even = x[::2].astype(np.int32)
        odd = x[1::2].astype(np.int32)
        pred = (even + np.vstack((even[1:], even[-1:]))) // 2
        detail = (odd - pred[: len(odd)]).astype("<i2")
        update = lift_update(detail, len(even))
        blob = codec((even + update).astype("<i2").tobytes(), "pack", 2, channels)
    elif mode == "curve":
        if channels > 254 or tolerance < 0:
            raise ValueError("invalid curve parameters")
        knots = curves(x, tolerance)
        blob = codec(knots.tobytes(), "pack", 2, channels + 1)
        meta["peak_counts"] = tolerance
    elif mode == "band":
        from scipy.signal import firwin, kaiserord, resample_poly, fftconvolve

        if not (
            rate and factor >= 1 and high and 0 <= low < high < rate / (2 * factor)
        ):
            raise ValueError("require 0 <= low < high < output Nyquist")
        width = min(rate / (2 * factor) - high, low if low else high)
        taps, beta = kaiserord(80, width / (rate / 2))
        if taps > 1000001:
            raise ValueError("transition too narrow")
        edges = [low, high] if low else high
        h = firwin(taps | 1, edges, pass_zero=not low, fs=rate, window=("kaiser", beta))
        if factor == 1:
            y = fftconvolve(x, h[:, None], mode="same", axes=0)
        else:
            y = resample_poly(x, 1, factor, axis=0, window=h, padtype="constant")
        base = np.rint(y).clip(-32767, 32767).astype("<i2")
        blob = codec(base.tobytes(), "pack-blocks", 2, channels, 65536)
        meta.update(
            rate=rate,
            factor=factor,
            low=low,
            high=high,
            taps=h.tolist(),
            padding="zero",
            output_rate=rate / factor,
            phase="centered",
        )
    else:
        raise ValueError("unknown mode")
    meta["base"] = sha(blob)
    files = {"base.bps": blob}
    if exact:
        if mode == "lift":
            diff = detail
        else:
            y = expand(meta, blob)
            diff = (x - y).astype("<i2")
        residual = codec(diff.tobytes(), "pack", 2, channels)
        files["correction.bps"] = residual
        meta["correction"] = sha(residual)
    files["manifest.json"] = json.dumps(meta, sort_keys=True).encode()
    return files


def expand(meta, blob):
    if sha(blob) != meta["base"]:
        raise ValueError("wrong base")
    n, c = meta["frames"], meta["channels"]
    v = np.frombuffer(codec(blob, "unpack"), "<i2")
    if meta["mode"] == "curve":
        return interpolate(v.reshape(-1, c + 1), n)
    return np.repeat(v.reshape(-1, c), meta.get("factor", 1), axis=0)[:n]


def lift_update(detail, n):
    d = np.pad(detail.astype(np.int32), ((1, 1), (0, 0)), mode="edge")
    return (d[:n] + d[1 : n + 1] + 2) // 4


def restore(files):
    meta = json.loads(files["manifest.json"])
    correction = files["correction.bps"]
    if meta["version"] != 1 or sha(correction) != meta["correction"]:
        raise ValueError("wrong correction")
    y = expand(meta, files["base.bps"])
    diff = np.frombuffer(codec(correction, "unpack-lossless"), "<i2")
    if meta["mode"] == "lift":
        detail = diff.reshape(meta["frames"] // 2, meta["channels"])
        even = (y - lift_update(detail, len(y))).astype("<i2").astype(np.int32)
        pred = (even + np.vstack((even[1:], even[-1:]))) // 2
        result = np.empty((meta["frames"], meta["channels"]), dtype="<i2")
        result[::2] = even
        result[1::2] = pred[: len(detail)] + detail
        raw = result.tobytes()
    else:
        raw = (y + diff.reshape(y.shape)).astype("<i2").tobytes()
    if sha(raw) != meta["source"]:
        raise ValueError("reconstruction mismatch")
    return raw


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", choices=["adaptive", "curve", "band", "lift", "restore"])
    p.add_argument("source", type=Path)
    p.add_argument("destination", type=Path)
    p.add_argument("--channels", type=int)
    p.add_argument("--rate", type=float)
    p.add_argument("--low", type=float, default=0)
    p.add_argument("--high", type=float)
    p.add_argument("--factor", type=int, default=1)
    p.add_argument("--tolerance", type=int, default=2)
    p.add_argument("--percent", default="1")
    p.add_argument("--base-only", action="store_true")
    args = p.parse_args()
    if args.mode == "restore":
        raw = restore(
            {
                k: (args.source / k).read_bytes()
                for k in ("manifest.json", "correction.bps", "base.bps")
            }
        )
        with args.destination.open("xb") as f:
            f.write(raw)
    else:
        if not args.channels:
            p.error("--channels is required")
        files = derive(
            args.source.read_bytes(),
            args.channels,
            args.mode,
            rate=args.rate,
            low=args.low,
            high=args.high,
            factor=args.factor,
            tolerance=args.tolerance,
            percent=args.percent,
            exact=not args.base_only,
        )
        if (
            not args.base_only
            and sha(restore(files)) != json.loads(files["manifest.json"])["source"]
        ):
            raise ValueError("verification failed")
        args.destination.mkdir()
        for name, data in files.items():
            (args.destination / name).write_bytes(data)
