"""Verify method 7 with the independent NumPy decoder and time the Rust library."""

import argparse
import struct
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from eeg import CHANNELS, eeg
from eeg_spatial import decode, transform
from real import digest, run


def check_blocks(blob, raw, allow_ordered=False):
    assert blob[:6] == b"BPX1\x02\x40"
    pos = 6
    offset = 0
    while n := struct.unpack_from("<I", blob, pos)[0]:
        _, m, tag = struct.unpack_from("<IIB", blob, pos)
        pos += 9
        payload = blob[pos : pos + m]
        if tag == 7 or (allow_ordered and tag == 8):
            start = CHANNELS if tag == 8 else 0
            end = start
            for _ in range(CHANNELS):
                count = payload[end]
                assert count <= 4
                end += 1 + 2 * count
            delta = transform(decode(payload[end:], n), payload[start:end], True)
            if tag == 8:
                perm = list(payload[:CHANNELS])
                assert sorted(perm) == list(range(CHANNELS))
                delta = delta[:, np.argsort(perm)]
            data = delta.cumsum(axis=0, dtype=np.int32).astype("<i2").tobytes()
            assert data == raw[offset : offset + n]
        else:
            assert tag in (0, 1, 2)
        pos += m
        offset += n
    assert offset == len(raw) and pos + 36 == len(blob)


def main(folder, old):
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "--bin",
            "biosignal-codec",
            "--example",
            "spatial_bench",
        ],
        check=True,
    )
    with tempfile.TemporaryDirectory() as tmp:
        inputs = []
        for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
            sha, name = line.split()
            edf = (folder / name).read_bytes()
            assert digest(edf) == sha
            raw = eeg(edf)
            path = Path(tmp) / Path(name).with_suffix(".i16")
            path.write_bytes(raw)
            inputs.append(path)
            legacy = run(raw, "pack", 2, CHANNELS, exe=old)
            for cap in (1048576, 65536):
                blob = run(legacy, "repack-spatial", cap)
                assert blob == run(raw, "pack-spatial", CHANNELS, cap)
                check_blocks(blob, raw)
                assert run(blob, "unpack") == raw
                assert run(run(blob, "repack", cap), "unpack-lossless", exe=old) == raw
        subprocess.run(["target/release/examples/spatial_bench", *inputs], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("old", help="path to the release at commit 22925b3")
    args = parser.parse_args()
    main(args.folder, args.old)
