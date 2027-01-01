"""Measure digital EEG samples in the pinned PhysioNet EEGMMIDB EDF+ files."""

import json
import sys
from pathlib import Path
from time import perf_counter

import numpy as np
from real import binary, check, digest, measure_windows, run

CHANNELS = 64
RATE = 160
STRIDE = 2 * CHANNELS


def eeg(edf):
    # This layout is specific to the nine verified EDF+C inputs.
    assert int(edf[184:192]) == 16896 and edf[192:197] == b"EDF+C"
    assert int(edf[252:256]) == 65 and float(edf[244:252]) == 1
    assert edf[1280:1296].strip() == b"EDF Annotations"
    sizes = np.frombuffer(edf, "S8", 65, 256 + 216 * 65).astype(int)
    assert (sizes[:64] == RATE).all() and sizes[64] == 80
    records = np.frombuffer(edf, "<i2", offset=16896).reshape(
        int(edf[236:244]), sizes.sum()
    )
    signals = records[:, : 64 * RATE].reshape(-1, 64, RATE)
    raw = signals.transpose(0, 2, 1).copy()
    assert not np.any(raw == -32768)
    assert np.array_equal(raw.transpose(0, 2, 1), signals)
    return raw.tobytes()


def main(folder, old):
    for line in Path(__file__).with_suffix(".sha256").read_text().splitlines():
        sha, name = line.split()
        edf = (folder / name).read_bytes()
        assert digest(edf) == sha
        raw = eeg(edf)
        for mode, args in [
            ("reference", ("pack", 2, 64)),
            ("default", ("pack", 2, 64)),
            ("small", ("pack-blocks", 2, 64, 65536)),
            ("medium", ("pack-blocks", 2, 64, 262144)),
            ("extended", ("pack-extended", 2, 64, 65536)),
            ("archive", ("pack-extended", 2, 64, 1048576)),
            ("split", ("pack-split", 2, 64, 1048576)),
            ("dense", ("pack-dense", 2, 64, 1048576)),
            ("lossy", ("pack-lossy-i16", 64, 1)),
            ("adaptive", ("pack-adaptive", 64, 1, 1048576)),
        ]:
            exe = old if mode == "reference" else binary
            start = perf_counter()
            blob = run(raw, *args, exe=exe)
            stats = {
                "record": name,
                "mode": mode,
                "raw": len(raw),
                "stored": len(blob),
                "encode_ms": round((perf_counter() - start) * 1000, 2),
            }
            decoded = run(blob, "unpack")
            if blob[:4] != b"BPX1":
                assert run(blob, "unpack", exe=old) == decoded
            if blob[:4] == b"BPL1":
                stats.update(check(blob, raw, decoded, CHANNELS))
                stats["changed"] = int(
                    np.count_nonzero(
                        np.frombuffer(raw, "<i2") != np.frombuffer(decoded, "<i2")
                    )
                )
            else:
                assert raw == decoded
            for key, frames in [("short", 32), ("epoch", 640)]:
                stats[key] = measure_windows(
                    blob, decoded, exe, STRIDE, frames * STRIDE
                )
            print(json.dumps(stats), flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2])
