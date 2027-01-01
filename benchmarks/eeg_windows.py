"""Explore Zstandard window sizes without changing spatial predictors or decoding."""

import ctypes as ct
import struct
import subprocess
import sys
import tempfile
from contextlib import ExitStack
from itertools import product
from pathlib import Path

from eeg import eeg
from eeg_entropy import zstd
from real import digest, run

# Compete only against the existing payload. Both searches retain its size as a ceiling.
SEARCHES = {
    "2": list(product([13, 14, 15, 16, 17, 20], [8, 12, 16, 19])),
    "3": list(product([15, 16, 17, 20], [7, 8, 10, 12])),
}


def optimize(blob, contexts):
    result = bytearray(blob[:6])
    pos = 6
    while len(blob) - pos > 36:
        n, m, tag = struct.unpack_from("<IIB", blob, pos)
        end = pos + 9 + m
        winner = blob[pos:end]
        if tag in (7, 8):
            i = pos + 9 + (64 if tag == 8 else 0)
            for _ in range(64):
                i += 1 + 2 * blob[i]
            buf = ct.create_string_buffer(n)
            decoded = zstd.ZSTD_decompress(buf, n, blob[i:end], end - i)
            if decoded != n:
                raise ValueError("invalid spatial payload")
            meta = blob[pos + 9 : i]
            dst = ct.create_string_buffer(n + 65536)
            for ctx in contexts:
                size = zstd.ZSTD_compress2(ctx, dst, len(dst), buf, n)
                if zstd.ZSTD_isError(size):
                    raise ValueError("compression failed")
                if 9 + len(meta) + size < len(winner):
                    winner = (
                        struct.pack("<IIB", n, len(meta) + size, tag)
                        + meta
                        + dst.raw[:size]
                    )
        result.extend(winner)
        pos = end
    result.extend(blob[pos:])
    return bytes(result)


def compressor(stack, window, hash_log):
    ctx = zstd.ZSTD_createCCtx()
    if not ctx:
        raise MemoryError
    stack.callback(zstd.ZSTD_freeCCtx, ctx)
    for k, v in [(100, 1), (101, window), (102, hash_log), (105, 7), (107, 2)]:
        if zstd.ZSTD_isError(zstd.ZSTD_CCtx_setParameter(ctx, k, v)):
            raise ValueError("unsupported parameter")
    return ctx


def main(folder):
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        groups = {
            key: [compressor(stack, *pair) for pair in params]
            for key, params in SEARCHES.items()
        }
        for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
            sha, name = line.split()
            edf = (folder / name).read_bytes()
            assert digest(edf) == sha
            raw = eeg(edf)
            stem = Path(name).stem
            (root / f"{stem}.i16").write_bytes(raw)
            for cap in (1048576, 65536):
                for mode in ("ordered", "tuned"):
                    blob = run(raw, "pack-spatial", 64, cap, mode)
                    (root / f"{cap}-{mode}-{stem}").write_bytes(blob)
                    for suffix, contexts in groups.items():
                        trial = optimize(blob, contexts)
                        assert run(trial, "unpack") == raw
                        (root / f"{cap}-{mode}{suffix}-{stem}").write_bytes(trial)
        subprocess.run(
            [
                "target/release/examples/entropy_bench",
                root,
                "ordered",
                "ordered2",
                "ordered3",
                "tuned",
                "tuned2",
                "tuned3",
            ],
            check=True,
        )


if __name__ == "__main__":
    main(Path(sys.argv[1]))
