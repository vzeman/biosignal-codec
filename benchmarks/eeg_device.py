"""Verify device streams against previous readers and time the Rust implementation."""

import subprocess
import sys
import tempfile
from pathlib import Path

from eeg import eeg
from real import digest, run

source, previous, method7 = map(Path, sys.argv[1:])
subprocess.run(
    [
        "cargo",
        "build",
        "--locked",
        "--release",
        "--bin",
        "biosignal-codec",
        "--example",
        "device_bench",
    ],
    check=True,
)
with tempfile.TemporaryDirectory() as folder:
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
        sha, name = line.split()
        data = (source / name).read_bytes()
        assert digest(data) == sha
        x = eeg(data)
        (Path(folder) / Path(name).with_suffix(".i16")).write_bytes(x)
        for cap in [16384, 65536, 262144]:
            old = run(x, "pack-spatial", 64, cap, "tuned", exe=previous)
            assert run(old, "unpack") == x
            assert run(x, "pack-spatial", 64, cap, "tuned") == old
            for profile in ["device", "device-rice"]:
                blob = run(x, "pack-spatial", 64, cap, profile)
                assert run(blob, "unpack") == x
                assert run(blob, "unpack", exe=previous) == x
                if profile == "device":
                    assert run(blob, "unpack", exe=method7) == x
                assert run(old, "repack-spatial", cap, profile) == blob
                assert run(run(blob, "repack", cap), "unpack", exe=method7) == x
    subprocess.run(["target/release/examples/device_bench", folder], check=True)
