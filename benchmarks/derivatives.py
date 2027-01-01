"""Measure offline derivatives and mixed float32 transforms on real signal excerpts."""

from pathlib import Path
import sys
import json
import time
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "examples"))
from layers import codec, derive, restore, sha, expand

for line in Path(__file__).with_name("records.sha256").read_text().splitlines():
    digest, name = line.split()
    data = (Path(sys.argv[1]) / name).read_bytes()
    assert sha(data) == digest
    raw = data[: 4 * 1048576]
    x = np.frombuffer(raw, "<i2").reshape(-1, 2)
    rate = 128 if name.startswith("00") else 8000
    for mode in ["adaptive", "curve", "lift", "band"]:
        start = time.perf_counter()
        files = derive(
            raw,
            2,
            mode,
            rate=rate,
            high=24 if rate == 128 else 400,
            factor=2 if rate == 128 else 8,
        )
        encoded = time.perf_counter()
        assert restore(files) == raw
        restored = time.perf_counter()
        result = dict(
            record=name,
            mode=mode,
            raw=len(raw),
            base=len(files["base.bps"]),
            total=sum(map(len, files.values())),
            encode_ms=round((encoded - start) * 1000, 1),
            restore_ms=round((restored - encoded) * 1000, 1),
        )
        if mode == "curve":
            y = expand(json.loads(files["manifest.json"]), files["base.bps"])
            result["peak"] = int(np.abs(x.astype(int) - y).max())
            assert result["peak"] <= 2
        print(json.dumps(result), flush=True)
    f = (x.astype("<f4") / np.float32(1000)).tobytes()
    bps = codec(f, "pack", 4, 2)
    bpx = codec(f, "pack-extended", 4, 2, 1048576)
    assert codec(bpx, "unpack") == f
    bpf = codec(bps, "convert-f32", 1, 16384)
    a = np.frombuffer(f, "<f4").astype(float).reshape(-1, 16384, 2)
    b = np.frombuffer(codec(bpf, "unpack"), "<f4").astype(float).reshape(a.shape)
    sd = a.std(axis=1)
    assert (np.abs(a - b).max(axis=1) <= 0.04 * sd).all()
    assert (np.mean((a - b) ** 2, axis=1) ** 0.5 <= 0.01 * sd).all()
    print(
        json.dumps(
            dict(
                record=name,
                mode="float",
                raw=len(f),
                bps=len(bps),
                bpx=len(bpx),
                bpf=len(bpf),
            )
        ),
        flush=True,
    )
