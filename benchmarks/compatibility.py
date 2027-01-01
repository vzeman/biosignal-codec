"""Cross-version migration check using a separately built v0.3.0 binary."""

import hashlib
from pathlib import Path
import subprocess
import sys

import numpy as np


def run(exe, raw, *args):
    return subprocess.check_output([exe, *map(str, args)], input=raw)


new = "target/release/biosignal-codec"
old = sys.argv[2]
for line in Path(__file__).with_name("records.sha256").read_text().splitlines():
    digest, name = line.split()
    raw = (Path(sys.argv[1]) / name).read_bytes()
    assert hashlib.sha256(raw).hexdigest() == digest
    legacy = run(old, raw, "pack", 2, 2)
    extended = run(new, legacy, "repack-extended", 65536)
    back = run(new, extended, "repack", 1048576)
    assert run(old, back, "unpack-lossless") == raw
    assert run(new, extended, "unpack") == raw
    excerpt = raw[:4194304]
    f32 = (np.frombuffer(excerpt, "<i2").astype("<f4") / 1000).tobytes()
    floats = run(old, f32, "pack", 4, 2)
    for writer in [old, new]:
        for blob in [
            run(writer, excerpt, "pack-lossy-i16", 2, 1),
            run(writer, floats, "convert-f32", 1, 16384),
        ]:
            assert run(new, blob, "unpack") == run(old, blob, "unpack")
    print(name, "passed")
