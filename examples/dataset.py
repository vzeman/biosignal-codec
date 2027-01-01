"""Map-style i16 training dataset. Construct before starting loader workers."""

import os

from windows import Windows


class SignalDataset:
    def __init__(self, path, digest, channels, starts, frames, *, index=None):
        if not (1 <= channels <= 255 and 0 < 2 * frames * channels <= 16 << 20):
            raise ValueError("invalid window layout")
        self.path = path
        self.digest = digest
        self.channels = channels
        self.starts = starts
        self.length = frames * 2 * channels
        self.index = index
        self.pid = None
        self.reader = None

    def __getstate__(self):
        return dict(vars(self), reader=None, pid=None)

    def __len__(self):
        return len(self.starts)

    def __getitem__(self, i):
        return self.__getitems__([i])[0]

    def __getitems__(self, indices):
        import numpy as np

        if self.pid != os.getpid():
            self.reader = Windows(self.path, self.digest, index=self.index)
            self.pid = os.getpid()
        limit = min(4096, (16 << 20) // self.length)
        windows = []
        for off in range(0, len(indices), limit):
            ranges = [
                (int(self.starts[i]) * self.channels * 2, self.length)
                for i in indices[off : off + limit]
            ]
            for view in self.reader.read_many(ranges):
                # Writable output for in-place augmentation and torch.from_numpy.
                windows.append(
                    np.frombuffer(view, "<i2").reshape(-1, self.channels).copy()
                )
        return windows

    def close(self):
        if self.pid == os.getpid() and self.reader is not None:
            self.reader.close()
            self.reader = self.pid = None
