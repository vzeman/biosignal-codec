"""Lossless EEG spatial prediction experiment. No production format changes."""

import ctypes as ct
import json
import sys
from ctypes.util import find_library
from pathlib import Path

import numpy as np
from eeg import CHANNELS, eeg
from real import digest, run

zstd = ct.CDLL(
    find_library("zstd")
    or ("/opt/homebrew/lib/libzstd.dylib" if sys.platform == "darwin" else "libzstd.so")
)
zstd.ZSTD_compress.argtypes = [
    ct.c_void_p,
    ct.c_size_t,
    ct.c_void_p,
    ct.c_size_t,
    ct.c_int,
]
zstd.ZSTD_decompress.argtypes = [ct.c_void_p, ct.c_size_t, ct.c_void_p, ct.c_size_t]
zstd.ZSTD_compress.restype = zstd.ZSTD_decompress.restype = ct.c_size_t


def encode(residual):
    d = residual.astype("<i2")
    planes = (
        ((d << 1) ^ (d >> 15))
        .view("u1")
        .reshape(len(d), CHANNELS, 2)
        .transpose(1, 2, 0)
        .tobytes()
    )
    dst = ct.create_string_buffer(len(planes) + 65536)
    n = zstd.ZSTD_compress(dst, len(dst), planes, len(planes), 3)
    assert n <= len(dst)
    return dst.raw[:n]


def decode(blob, n):
    buf = ct.create_string_buffer(n)
    assert zstd.ZSTD_decompress(buf, n, blob, len(blob)) == n
    codes = (
        np.frombuffer(buf, "u1")
        .reshape(CHANNELS, 2, -1)
        .transpose(2, 0, 1)
        .copy()
        .view("<u2")
        .reshape(-1, CHANNELS)
        .astype(np.int32)
    )
    return (codes >> 1) ^ -(codes & 1)


def model(delta, limit):
    # Greedy regression in EDF order. Fit against temporal differences.
    x = delta.astype(float)
    gram = x.T @ x
    gram += np.eye(CHANNELS) * max(1, np.trace(gram) / CHANNELS * 1e-5)
    meta = bytearray()
    for c in range(CHANNELS):
        refs = []
        coeff = []
        corr = gram[:c, c].copy()
        variance = np.diag(gram)[:c].copy()
        for _ in range(min(c, limit)):
            score = corr**2 / np.maximum(variance, 1e-10)
            score[refs] = 0
            j = int(score.argmax())
            if score[j] < 0.001 * gram[c, c]:
                break
            refs.append(j)
            sub = gram[np.ix_(refs, refs)]
            coeff = np.linalg.solve(sub, gram[refs, c])
            corr = gram[:c, c] - gram[:c, refs] @ coeff
            variance = np.diag(gram)[:c] - (
                gram[:c, refs] * np.linalg.solve(sub, gram[refs, :c]).T
            ).sum(axis=1)
        terms = [
            (j, int(np.clip(round(w * 64), -128, 127)))
            for j, w in zip(refs, coeff)
            if abs(w * 64) >= 0.5
        ]
        meta.append(len(terms))
        for j, q in terms:
            meta.extend([j, q & 255])
    return bytes(meta)


def transform(d, meta, inverse):
    out = d.copy()
    pos = 0
    for c in range(CHANNELS):
        count = meta[pos]
        pos += 1
        if not count:
            continue
        acc = np.zeros(len(d), dtype=np.int32)
        for _ in range(count):
            j, q = meta[pos : pos + 2]
            pos += 2
            assert j < c
            acc += (out if inverse else d)[:, j] * (q if q < 128 else q - 256)
        pred = (acc + 32) >> 6
        out[:, c] = (d[:, c] + (pred if inverse else -pred)).astype("<i2")
    assert pos == len(meta)
    return out


def measure(raw, cap, record):
    # Actual BPS1 block sizes allow falling back to legacy methods per block.
    stream = run(raw, "pack-blocks", 2, CHANNELS, cap)
    offset = 6
    sizes = {k: 42 for k in [1, 2, 4, 8]}
    best = 42
    for start in range(0, len(raw), cap):
        chunk = raw[start : start + cap]
        n = int.from_bytes(stream[offset : offset + 4], "little")
        m = int.from_bytes(stream[offset + 4 : offset + 8], "little")
        assert n == len(chunk)
        offset += 9 + m
        x = np.frombuffer(chunk, "<i2").reshape(-1, CHANNELS)
        delta = np.diff(x, axis=0, prepend=np.zeros((1, CHANNELS), dtype="<i2")).astype(
            np.int32
        )
        winner = m
        for k in sizes:
            meta = model(delta, k)
            blob = encode(transform(delta, meta, False))
            recovered = (
                transform(decode(blob, n), meta, True)
                .cumsum(axis=0, dtype=np.int32)
                .astype("<i2")
            )
            assert recovered.tobytes() == chunk
            size = len(meta) + len(blob)
            sizes[k] += 9 + min(m, size)
            winner = min(winner, size)
        best += 9 + winner
    assert offset + 36 == len(stream)
    print(
        json.dumps(
            {
                "record": record,
                "cap": cap,
                "bps": len(stream),
                "spatial": sizes,
                "best": best,
            }
        ),
        flush=True,
    )


if __name__ == "__main__":
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
        sha, name = line.split()
        edf = (Path(sys.argv[1]) / name).read_bytes()
        assert digest(edf) == sha
        raw = eeg(edf)
        for cap in [1048576, 65536]:
            measure(raw, cap, name)
