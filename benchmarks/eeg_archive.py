"""Verify lossless archive repacking on held-out EEG and time the Rust codec."""

import struct
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from eeg import eeg
from real import digest, run

source, previous, legacy = map(Path, sys.argv[1:4])
subprocess.run(
    [
        "cargo",
        "build",
        "--locked",
        "--release",
        "--bin",
        "biosignal-codec",
        "--example",
        "archive_bench",
    ],
    check=True,
)
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
        sha, name = line.split()
        data = (source / name).read_bytes()
        assert digest(data) == sha
        (folder / Path(name).with_suffix(".i16")).write_bytes(eeg(data))
    counts = Counter()
    for subject in (1, 2, 3):

        def read(r, subject=subject):
            return (folder / f"S00{subject}R0{r}.i16").read_bytes()

        small = folder / "small"
        large = folder / "large"
        model = folder / "archive"
        for path, cap in [(small, 32768), (large, 1048576)]:
            args = ("train-spatial", 64, "eco", cap)
            path.write_bytes(run(read(1), *args, exe=previous))
            assert path.read_bytes() == run(read(1), *args)
        model.write_bytes(run(read(1), "train-spatial", 64, "archive"))
        for r in (3, 4):
            x = read(r)
            old = run(x, "pack-upload", 64, 32768, small, exe=previous)
            assert run(x, "pack-upload", 64, 32768, small) == old
            assert run(old, "unpack") == x
            source = run(old, "expand-upload")
            blob = run(source, "repack-upload", 1048576, model)
            assert blob == run(x, "pack-upload", 64, 1048576, model)
            assert run(blob, "unpack") == x
            archive = run(blob, "expand-upload")
            assert archive == run(x, "pack-trained", 64, 1048576, model)
            assert run(archive, "unpack") == x
            eco = run(x, "pack-upload", 64, 1048576, large, exe=previous)
            assert len(blob) <= len(eco)
            assert run(archive, "repack-upload", 1048576, large) == eco
            bps = run(archive, "repack", 65536)
            assert run(bps, "unpack", exe=previous) == x
            assert run(bps, "unpack", exe=legacy) == x
            pos = 4 + model.stat().st_size
            while pos < len(blob) - 36:
                _, m, tag = struct.unpack_from("<IIB", blob, pos)
                counts[blob[pos + 9] if tag == 27 else 0] += 1
                pos += 9 + m
            assert pos == len(blob) - 36
    print("Selected orders", sorted(counts.items()), file=sys.stderr)
    if "--check-only" not in sys.argv:
        subprocess.run(["target/release/examples/archive_bench", folder], check=True)
