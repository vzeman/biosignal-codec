"""Generate verified fixtures and compare with a pre-method-23 executable."""

import struct
import sys
from pathlib import Path
from time import perf_counter_ns

from eeg import eeg
from real import digest, run

source, folder, previous = map(Path, sys.argv[1:])
folder.mkdir(exist_ok=True)
print("record,cap,profile,raw,stored,blocks,rice,encode_ns")
for line in Path(__file__).with_name("eeg.sha256").read_text().splitlines():
    sha, name = line.split()
    data = (source / name).read_bytes()
    assert digest(data) == sha
    x = eeg(data)
    s = Path(name).stem
    (folder / f"{s}.i16").write_bytes(x)
    for cap in [1048576, 65536, 16384]:
        for label in (
            ["standard", "tuned"] if cap == 16384 else ["global", "adaptive", "packed"]
        ):
            args = [] if label == "standard" else [label]
            start = perf_counter_ns()
            blob = run(x, "pack-spatial", 64, cap, *args)
            elapsed = perf_counter_ns() - start
            assert run(blob, "unpack") == x
            if label != "packed":
                assert run(blob, "unpack", exe=previous) == x
            else:
                assert run(run(blob, "repack", cap), "unpack", exe=previous) == x
            if label == "global":
                assert blob == run(x, "pack-spatial", 64, cap, label, exe=previous)
            pos = 6
            tags = []
            while pos < len(blob) - 36:
                tags.append(blob[pos + 8])
                pos += 9 + struct.unpack_from("<I", blob, pos + 4)[0]
            print(
                s,
                cap,
                label,
                len(x),
                len(blob),
                len(tags),
                tags.count(23),
                elapsed,
                sep=",",
                flush=True,
            )
            (folder / f"{cap}-{label}-{s}").write_bytes(blob)
