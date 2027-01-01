"""Measure bases and verified complete recovery packages for 64-channel EEG."""

import json
import sys
from pathlib import Path

import numpy as np
from eeg import CHANNELS, RATE, eeg
from layers import derive, expand, restore
from real import digest


def main(folder):
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
        sha, name = line.split()
        edf = (folder / name).read_bytes()
        assert digest(edf) == sha
        raw = eeg(edf)
        for mode in ("adaptive", "curve", "lift", "band"):
            files = derive(
                raw, CHANNELS, mode, rate=RATE, low=1, high=30, factor=2, tolerance=2
            )
            assert restore(files) == raw
            row = {
                "record": name,
                "mode": mode,
                "base": len(files["base.bps"]),
                "total": sum(map(len, files.values())),
            }
            if mode == "curve":
                y = expand(json.loads(files["manifest.json"]), files["base.bps"])
                row["peak"] = int(
                    np.abs(
                        np.frombuffer(raw, "<i2").reshape(y.shape).astype(int) - y
                    ).max()
                )
                assert row["peak"] <= 2
            print(json.dumps(row), flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
