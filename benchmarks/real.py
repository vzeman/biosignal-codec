"""Measure full local PhysioNet records. Never publish source samples."""

import hashlib
import json
import random
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from statistics import median
from time import perf_counter

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "examples"))
from windows import Windows

binary = "target/release/biosignal-codec"


def run(data, *args, exe=binary):
    return subprocess.check_output([exe, *map(str, args)], input=data)


def digest(x):
    return hashlib.sha256(x).hexdigest()


def measure_windows(data, decoded, exe, stride=4, window=4096):
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "signal"
        path.write_bytes(data)
        index = None
        stats = {}
        if exe == binary:
            idx = run(b"", "index", path)
            side = path.with_suffix(".idx")
            side.write_bytes(idx)
            index = (side, digest(idx))
            stats["index_bytes"] = len(idx)
        rng = random.Random(123)
        offsets = [
            (stride * rng.randrange((len(decoded) - window) // stride), window)
            for _ in range(128)
        ]
        expected = digest(decoded)
        for lazy in [False, True] if index else [False]:
            opens, times = [], []
            for _ in range(3):
                start = perf_counter()
                with Windows(path, expected, exe, index=index if lazy else None) as r:
                    opens.append(perf_counter() - start)
                    start = perf_counter()
                    if lazy:
                        out = [
                            x
                            for i in range(0, 128, 32)
                            for x in r.read_many(offsets[i : i + 32])
                        ]
                    else:
                        out = [r.read(p, n) for p, n in offsets]
                    times.append(perf_counter() - start)
                    assert len(out) == len(offsets)
                    assert all(
                        x == decoded[p : p + n] for x, (p, n) in zip(out, offsets)
                    )
            stats["lazy_ms" if lazy else "open_ms"] = round(1000 * median(opens), 2)
            stats["batch_ms" if lazy else "single_ms"] = round(1000 * median(times), 2)
        return stats


def check(data, raw, decoded, channels=2):
    offset, start, worst, peak, blocks = 39, 0, 0, 0, 0
    while n := struct.unpack_from("<I", data, offset)[0]:
        m = struct.unpack_from("<I", data, offset + 4)[0]
        offset += 9 + m
        x, y = [
            np.frombuffer(v, "<i2", n // 2, start).reshape(-1, channels).astype(float)
            for v in (raw, decoded)
        ]
        start += n
        blocks += 1
        assert np.array_equal(x == -32768, y == -32768)
        for a, b in zip(x.T, y.T):
            valid = a != -32768
            if valid.any():
                sd = a[valid].std()
                e = (a - b)[valid]
                rms = np.mean(e**2) ** 0.5
                assert rms <= 0.01 * sd + 1e-10 and abs(e).max() <= 0.04 * sd + 1e-10
                worst = max(worst, 100 * rms / sd if sd else 0)
                peak = max(peak, int(abs(e).max()))
    assert start == len(raw)
    return {"blocks": blocks, "worst_pct": round(worst, 6), "peak": peak}


if __name__ == "__main__":
    old = sys.argv[2]
    root = Path(sys.argv[1])
    for line in (Path(__file__).with_name("records.sha256")).read_text().splitlines():
        sha, name = line.split()
        raw = (root / name).read_bytes()
        assert digest(raw) == sha
        for mode, args in [
            ("reference", ("pack", 2, 2)),
            ("default", ("pack", 2, 2)),
            ("small", ("pack-blocks", 2, 2, 65536)),
            ("extended", ("pack-extended", 2, 2, 65536)),
            ("split", ("pack-split", 2, 2, 1048576)),
            ("dense", ("pack-dense", 2, 2, 1048576)),
            ("archive", ("pack-extended", 2, 2, 1048576)),
            ("lossy", ("pack-lossy-i16", 2, 1)),
            ("adaptive", ("pack-adaptive", 2, 1, 1048576)),
        ]:
            if sys.argv[3:] and mode not in sys.argv[3:]:
                continue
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
                stats.update(check(blob, raw, decoded))
                if mode == "adaptive":
                    diff = np.frombuffer(raw, "<u2") - np.frombuffer(decoded, "<u2")
                    correction = run(diff.tobytes(), "pack", 2, 2)
                    recovered = np.frombuffer(
                        run(correction, "unpack"), "<u2"
                    ) + np.frombuffer(decoded, "<u2")
                    assert recovered.tobytes() == raw
                    stats["correction_bytes"] = len(correction)
            else:
                assert raw == decoded
            stats.update(measure_windows(blob, decoded, exe))
            print(json.dumps(stats), flush=True)
