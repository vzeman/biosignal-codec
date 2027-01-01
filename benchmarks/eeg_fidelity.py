"""Measure four-second error and band power on the same nine EEG recordings."""

import json
import sys
from pathlib import Path

import numpy as np
from eeg import CHANNELS, RATE, eeg
from real import check, digest, run

N = 4 * RATE


def epochs(samples):
    return samples[: len(samples) // N * N].astype(float).reshape(-1, N, CHANNELS)


def powers(frames):
    centered = frames - frames.mean(axis=1, keepdims=True)
    spec = np.abs(np.fft.rfft(centered * np.hanning(N)[None, :, None], axis=1)) ** 2
    freq = np.fft.rfftfreq(N, 1 / RATE)
    return {
        f"{lo}-{hi}": spec[:, (freq >= lo) & (freq < hi)].sum()
        for lo, hi in [(1, 4), (4, 8), (8, 13), (13, 30), (30, 45)]
    }


def main(folder):
    for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
        sha, name = line.split()
        edf = (folder / name).read_bytes()
        assert digest(edf) == sha
        # These EDF records map digital counts 1:1 to microvolts.
        for offset, expected in [
            (96, b"uV"),
            (104, b"-8092"),
            (112, b"8092"),
            (120, b"-8092"),
            (128, b"8092"),
        ]:
            values = np.frombuffer(edf, "S8", CHANNELS, 256 + 65 * offset)
            assert all(v.strip() == expected for v in values)
        raw = eeg(edf)
        x = np.frombuffer(raw, "<i2").reshape(-1, CHANNELS)
        volts = (x.astype(np.float64) * 1e-6).astype("<f4")
        bps = run(volts.tobytes(), "pack", 4, CHANNELS)
        bpx = run(volts.tobytes(), "pack-extended", 4, CHANNELS, 1048576)
        for blob in (bps, bpx):
            assert run(blob, "unpack") == volts.tobytes()
        for mode, blob in [
            ("standard", run(raw, "pack-lossy-i16", CHANNELS, 1)),
            ("adaptive", run(raw, "pack-adaptive", CHANNELS, 1, 1048576)),
            ("float", run(bps, "convert-f32", 1, 4096)),
        ]:
            decoded = run(blob, "unpack")
            row = {"record": name, "mode": mode, "stored": len(blob)}
            if mode == "float":
                row.update(float_bps=len(bps), float_bpx=len(bpx))
                a = volts.astype(float) * 1e6
                b = np.frombuffer(decoded, "<f4").reshape(x.shape).astype(float) * 1e6
                for i in range(0, len(a), 4096):
                    part = a[i : i + 4096]
                    diff = part - b[i : i + 4096]
                    sd = part.std(axis=0)
                    assert (np.sqrt((diff**2).mean(axis=0)) <= 0.01 * sd + 1e-10).all()
                    assert (np.abs(diff).max(axis=0) <= 0.04 * sd + 1e-10).all()
            else:
                check(blob, raw, decoded, CHANNELS)
                a = x.astype(float)
                b = np.frombuffer(decoded, "<i2").reshape(x.shape).astype(float)
            ref, got = epochs(a), epochs(b)
            sd = ref.std(axis=1)
            rms = np.mean((ref - got) ** 2, axis=1) ** 0.5
            ratio = 100 * rms[sd > 0] / sd[sd > 0]
            assert not np.any((sd == 0) & (rms > 0))
            before, after = powers(ref), powers(got)
            row.update(
                n=a.size,
                sse=float(((a - b) ** 2).sum()),
                peak_uv=float(np.abs(a - b).max()),
                windows=int(ratio.size),
                over_one=int((ratio > 1).sum()),
                worst_window_pct=float(ratio.max()),
                band_change_pct={
                    key: float((after[key] / v - 1) * 100) for key, v in before.items()
                },
            )
            print(json.dumps(row), flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
