"""Run with PATH="$PWD/target/release:$PATH" uv run --with scipy python tests/layers.py."""

import sys
import json
import tempfile
from pathlib import Path
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "examples"))
from layers import derive, restore, expand, sha, codec
from dataset import SignalDataset

rng = np.random.default_rng(42)
for n in [2, 3, 511, 1024, 5001]:
    x = rng.integers(-32767, 32768, (n, 3), dtype="<i2")
    raw = x.tobytes()
    for mode in ["adaptive", "curve", "lift", "band"]:
        files = derive(raw, 3, mode, rate=512, high=40, factor=4)
        assert restore(files) == raw
        if mode == "curve":
            y = expand(json.loads(files["manifest.json"]), files["base.bps"])
            assert np.abs(x.astype(int) - y).max() <= 2
        files["correction.bps"] += b"x"
        try:
            restore(files)
        except ValueError:
            pass
        else:
            raise AssertionError("corrupt layer accepted")

t = np.arange(4096) / 512
x = (10000 * (np.sin(2 * np.pi * 10 * t) + np.sin(2 * np.pi * 110 * t))).astype("<i2")
files = derive(x.tobytes(), 1, "band", rate=512, high=40, factor=4)
y = np.frombuffer(codec(files["base.bps"], "unpack"), "<i2")
assert len(y) == 1024
spectrum = np.abs(np.fft.rfft(y[128:-128])) / 384
assert spectrum[60] > 9900 and spectrum[108] < 5

with tempfile.TemporaryDirectory() as d:
    p = Path(d) / "file"
    p.write_bytes(codec(raw, "pack-blocks", 2, 3, 512))
    idx = Path(d) / "index"
    idx.write_bytes(codec(b"", "index", p))
    dataset = SignalDataset(
        p, sha(raw), 3, [499, 1, 24], 512, index=(idx, sha(idx.read_bytes()))
    )
    try:
        for i, v in zip([2, 0, 1, 2], dataset.__getitems__([2, 0, 1, 2]), strict=True):
            start = dataset.starts[i] * 6
            assert v.tobytes() == raw[start : start + 512 * 6]
    finally:
        dataset.close()
