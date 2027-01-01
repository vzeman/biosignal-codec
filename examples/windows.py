"""One persistent decoder per open recording. Standard library only."""

import hashlib
import pathlib
import struct
import subprocess
import tempfile


class Windows:
    def __init__(self, path, expected, binary="biosignal-codec", *, index=None):
        self.proc = subprocess.Popen(
            [binary, "windows", str(path), *(index or ())],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )
        try:
            n, digest = self.proc.stdout.readline().split()
            self.size = int(n)
            if digest.decode("ascii") != expected:
                raise ValueError("unexpected recording checksum")
        except BaseException:
            self.close()
            raise

    def read(self, offset, length):
        if not (
            0 <= offset <= self.size
            and 0 <= length <= min(16 << 20, self.size - offset)
        ):
            raise ValueError("invalid byte range")
        self.proc.stdin.write(f"{offset} {length}\n".encode("ascii"))
        self.proc.stdin.flush()
        data = self.proc.stdout.read(length)
        if len(data) != length:
            raise OSError("incomplete window")
        return data

    def read_many(self, ranges):
        """One request, in original batch order. Requires the updated CLI."""
        ranges = list(ranges)
        total = sum(n for _, n in ranges)
        if not ranges:
            return []
        if (
            len(ranges) > 4096
            or total > 16 << 20
            or any(
                not (0 <= p <= self.size and 0 <= n <= self.size - p) for p, n in ranges
            )
        ):
            raise ValueError("invalid batch")
        line = ",".join(f"{p} {n}" for p, n in ranges)
        self.proc.stdin.write((line + "\n").encode("ascii"))
        self.proc.stdin.flush()
        data = self.proc.stdout.read(total)
        if len(data) != total:
            raise OSError("incomplete batch")
        result = []
        start = 0
        for _, n in ranges:
            result.append(memoryview(data)[start : start + n])
            start += n
        return result

    def close(self):
        self.proc.stdin.close()
        self.proc.stdout.close()
        self.proc.wait()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


if __name__ == "__main__":
    raw = b"".join(struct.pack("<hh", i % 97, i % 173) for i in range(300000))
    with tempfile.TemporaryDirectory() as root:
        path = pathlib.Path(root) / "two-channel.bps"
        with path.open("wb") as target:
            subprocess.run(
                ["biosignal-codec", "pack", "2", "2"],
                input=raw,
                stdout=target,
                check=True,
            )
        with Windows(path, hashlib.sha256(raw).hexdigest()) as reader:
            for i in (262140, 50, 100000):
                data = reader.read(i * 4, 400)
                assert data == raw[i * 4 : i * 4 + 400]
                print("first sample", struct.unpack_from("<hh", data))
