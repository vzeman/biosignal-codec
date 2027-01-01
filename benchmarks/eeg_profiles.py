"""Cross-version validation and native benchmarking for spatial encoder profiles."""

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
            for cap in (1048576, 65536):
                legacy = run(raw, "pack", 2, 64, exe=args.legacy)
                for mode in [[], ["tuned"], ["search"], ["ordered"]]:
                    blob = run(raw, "pack-spatial", 64, cap, *mode)
                    assert blob == run(legacy, "repack-spatial", cap, *mode)
                    check_blocks(blob, raw, allow_ordered=mode == ["ordered"])
                    assert run(blob, "unpack") == raw
                    if mode != ["ordered"]:
                        assert run(blob, "unpack", exe=args.previous) == raw
                    if not mode:
                        assert (
                            run(raw, "pack-spatial", 64, cap, exe=args.previous) == blob
                        )
                    if mode == ["ordered"]:
                        assert (
                            run(
                                run(blob, "repack", cap),
                                "unpack-lossless",
                                exe=args.legacy,
                            )
                            == raw
                        )
        if not args.check_only:
            subprocess.run(
                ["target/release/examples/spatial_profiles", folder], check=True
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("legacy", help="BPS1 executable at 22925b3")
    parser.add_argument("previous", help="previous BPX1 method 7 executable")
    parser.add_argument("--check-only", action="store_true")
    main(parser.parse_args())
