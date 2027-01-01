"""Train on each participant's R01 and validate both held-out runs."""

import subprocess
import sys
import tempfile
from pathlib import Path

from eeg import eeg
from real import digest, run

source, previous, method7 = map(Path, sys.argv[1:4])
subprocess.run(
    [
        "cargo",
        "build",
        "--release",
        "--locked",
        "--bin",
        "biosignal-codec",
        "--example",
        "trained_bench",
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

        for mode in ("natural", "ordered", "rice", "ans"):
            model = folder / "model"
            model.write_bytes(run(read(1), "train-spatial", 64, mode))
            for r in (3, 4):
                x = read(r)
                for cap in (65536, 262144):
                    plain = run(x, "pack-trained", 64, cap, model)
                    upload = run(x, "pack-upload", 64, cap, model)
                    assert run(upload, "unpack") == x
                    assert run(upload, "expand-upload") == plain
                    assert run(plain, "unpack", exe=previous) == x
                    if mode == "natural":
                        assert run(plain, "unpack", exe=method7) == x
                    assert run(run(plain, "repack", cap), "unpack", exe=method7) == x
        for r in (3, 4):
            for mode in ("device", "device-rice"):
                args = ("pack-spatial", 64, 65536, mode)
                assert run(read(r), *args) == run(read(r), *args, exe=previous)
    if "--check-only" not in sys.argv:
        subprocess.run(["target/release/examples/trained_bench", folder], check=True)
