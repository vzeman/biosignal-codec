"""Verify Eco on held-out EEG with pre-method-24 and original BPS1 readers."""

import subprocess
import sys
import tempfile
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
        "eco_bench",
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
    for subject in (1, 2, 3):

        def read(r, subject=subject):
            return (folder / f"S00{subject}R0{r}.i16").read_bytes()

        ordered = folder / "ordered"
        train = ("train-spatial", 64, "ordered")
        old_model = run(read(1), *train, exe=previous)
        assert run(read(1), *train) == old_model
        ordered.write_bytes(old_model)
        model = folder / "eco"
        for cap in [16384, 32768, 65536, 131072, 262144]:
            model.write_bytes(run(read(1), "train-spatial", 64, "eco", cap))
            for r in (3, 4):
                x = read(r)
                old_args = ("pack-upload", 64, cap, ordered)
                old = run(x, *old_args, exe=previous)
                assert run(x, *old_args) == old
                assert run(old, "unpack") == x
                blob = run(x, "pack-upload", 64, cap, model)
                assert run(blob, "unpack") == x
                archive = run(blob, "expand-upload")
                assert archive == run(x, "pack-trained", 64, cap, model)
                assert run(archive, "unpack") == x
                bps = run(archive, "repack", cap)
                assert run(bps, "unpack", exe=previous) == x
                assert run(bps, "unpack", exe=legacy) == x
    if "--check-only" not in sys.argv:
        subprocess.run(["target/release/examples/eco_bench", folder], check=True)
