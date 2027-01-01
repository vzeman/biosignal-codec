"""Verify trained prefix codes and mobile repacking on held-out EEG."""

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
        "table_bench",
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

        eco = folder / "eco"
        model = folder / "table"
        for cap in (32768, 65536, 1048576):
            args = ("train-spatial", 64, "eco", cap)
            eco.write_bytes(run(read(1), *args, exe=previous))
            assert run(read(1), *args) == eco.read_bytes()
            for r in (3, 4):
                x = read(r)
                old = run(x, "pack-upload", 64, cap, eco, exe=previous)
                assert run(x, "pack-upload", 64, cap, eco) == old
                assert run(old, "unpack") == x
                prior = run(old, "expand-upload")
                for mode in ("table", "table-ar"):
                    model.write_bytes(run(read(1), "train-spatial", 64, mode))
                    blob = run(x, "pack-upload", 64, cap, model)
                    assert run(blob, "unpack") == x
                    assert run(prior, "repack-upload", cap, model) == blob
                    archive = run(blob, "expand-upload")
                    assert archive == run(x, "pack-trained", 64, cap, model)
                    assert run(archive, "unpack") == x
                    assert run(archive, "repack-upload", cap, eco) == old
                    bps = run(archive, "repack", cap)
                    assert run(bps, "unpack", exe=previous) == x
                    assert run(bps, "unpack", exe=legacy) == x
                    if cap == 32768:
                        large = folder / "large"
                        large.write_bytes(
                            run(read(1), "train-spatial", 64, "eco", 1048576)
                        )
                        mobile = run(archive, "repack-upload", 1048576, large)
                        assert run(mobile, "unpack", exe=previous) == x
                        assert mobile == run(x, "pack-upload", 64, 1048576, large)
    if "--check-only" not in sys.argv:
        subprocess.run(["target/release/examples/table_bench", folder], check=True)
