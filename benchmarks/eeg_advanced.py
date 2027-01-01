"""Verify lossless EEG profiles across releases and run the paired Rust benchmark."""

import argparse
import subprocess
import tempfile
from pathlib import Path

from eeg import eeg
from eeg_native import check_blocks
from real import digest, run


def main(args):
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "--bin",
            "biosignal-codec",
            "--example",
            "spatial_profiles",
        ],
        check=True,
    )
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
            sha, name = line.split()
            edf = (args.folder / name).read_bytes()
            assert digest(edf) == sha
            raw = eeg(edf)
            (folder / Path(name).with_suffix(".i16")).write_bytes(raw)
            legacy = run(raw, "pack", 2, 64, exe=args.legacy)
            for cap in (1048576, 65536):
                for mode in (
                    "window",
                    "global",
                    "joint",
                    "wavelet",
                    "ans",
                    "joint-ans",
                ):
                    blob = run(legacy, "repack-spatial", cap, mode)
                    assert run(blob, "unpack") == raw
                    if mode in ("window", "global"):
                        check_blocks(blob, raw, allow_ordered=mode == "global")
                        assert run(blob, "unpack", exe=args.previous) == raw
                    assert (
                        run(
                            run(blob, "repack", cap), "unpack-lossless", exe=args.legacy
                        )
                        == raw
                    )
                for mode in ("tuned", "ordered"):
                    previous = run(
                        raw, "pack-spatial", 64, cap, mode, exe=args.previous
                    )
                    assert run(previous, "unpack") == raw
                    assert run(raw, "pack-spatial", 64, cap, mode) == previous
        if not args.check_only:
            subprocess.run(
                ["target/release/examples/spatial_profiles", folder, "--advanced"],
                check=True,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("legacy", help="original BPS1 binary")
    parser.add_argument("previous", help="previous method 8 binary")
    parser.add_argument("--check-only", action="store_true")
    main(parser.parse_args())
