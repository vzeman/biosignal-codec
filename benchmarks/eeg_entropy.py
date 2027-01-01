"""Recompress BPX1 method 7 residuals without changing the model or decoder."""

import ctypes as ct
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from eeg import eeg
from eeg_spatial import zstd
from real import digest, run

zstd.ZSTD_createCCtx.restype = ct.c_void_p
zstd.ZSTD_CCtx_setParameter.argtypes = [ct.c_void_p, ct.c_int, ct.c_int]
zstd.ZSTD_compress2.argtypes = [
    ct.c_void_p,
    ct.c_void_p,
    ct.c_size_t,
    ct.c_void_p,
    ct.c_size_t,
]
zstd.ZSTD_freeCCtx.argtypes = [ct.c_void_p]
for fn in [zstd.ZSTD_CCtx_setParameter, zstd.ZSTD_compress2, zstd.ZSTD_freeCCtx]:
    fn.restype = ct.c_size_t
zstd.ZSTD_isError.argtypes = [ct.c_size_t]


def tuned(blob, ctx):
    result = bytearray(blob[:6])
    pos = 6
    while len(blob) - pos > 36:
        n, m, tag = struct.unpack_from("<IIB", blob, pos)
        end = pos + 9 + m
        winner = blob[pos:end]
        if tag == 7:
            i = pos + 9
            for _ in range(64):
                i += 1 + 2 * blob[i]
            buf = ct.create_string_buffer(n)
            assert zstd.ZSTD_decompress(buf, n, blob[i:end], end - i) == n
            dst = ct.create_string_buffer(n + 65536)
            size = zstd.ZSTD_compress2(ctx, dst, len(dst), buf, n)
            assert not zstd.ZSTD_isError(size)
            payload = blob[pos + 9 : i] + dst.raw[:size]
            if len(payload) < m:
                winner = struct.pack("<IIB", n, len(payload), tag) + payload
        result.extend(winner)
        pos = end
    result.extend(blob[pos:])
    return bytes(result)


def main(folder):
    ctx = zstd.ZSTD_createCCtx()
    assert ctx
    try:
        # ZSTD_c_compressionLevel, hashLog, minMatch, strategy (ZSTD_dfast)
        for key, value in [(100, 1), (102, 15), (105, 7), (107, 2)]:
            code = zstd.ZSTD_CCtx_setParameter(ctx, key, value)
            assert not zstd.ZSTD_isError(code)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
                sha, name = line.split()
                edf = (folder / name).read_bytes()
                assert digest(edf) == sha
                raw = eeg(edf)
                stem = Path(name).stem
                (root / f"{stem}.i16").write_bytes(raw)
                for cap in [1048576, 65536]:
                    base = run(raw, "pack-spatial", 64, cap)
                    trial = tuned(base, ctx)
                    (root / f"{cap}-current-{stem}").write_bytes(base)
                    (root / f"{cap}-tuned-{stem}").write_bytes(trial)
            subprocess.run(["target/release/examples/entropy_bench", root], check=True)
    finally:
        zstd.ZSTD_freeCCtx(ctx)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
