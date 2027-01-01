# Training, compression and migration

For training with small shuffled windows, **use a 64 KiB BPS1 copy and a trusted sidecar**. For a permanent archive keep standard BPS1 unless you have tested the extra BPX1 decode cost on your signals. The [illustrated design review](options.md) explains the algorithms. [FORMAT.md](../FORMAT.md) specifies the byte layout.

## Choose a writer

| CLI after `biosignal-codec` | Output | Old readers | Purpose |
|---|---|---|---|
| `pack 2 2` | BPS1 | Yes | Exact, standard 1 MiB cap, two 2-byte channels |
| `pack-blocks 2 2 65536` | BPS1 | Yes | Exact, lower random-read cost |
| `pack-split 2 2 1048576` | BPS1 | Yes | Exact, compare parent and halves |
| `pack-extended 2 2 1048576` | BPX1 | No | Exact, compete extra predictors and bit packing |
| `pack-spatial 64 1048576` | BPX1 | No | [Adaptive spatial prediction for i16 EEG](eeg.md#native-rust-spatial-prediction) |
| `pack-dense 2 2 1048576` | BPX1 | No | Exact, also test Rice partitions and splits |
| `pack-adaptive 2 1 1048576` | BPL1 | Yes | Two i16 channels, 1% centered RMS allowance |
| `convert-f32 1 16384` | BPF1 | Yes | Float32 BPS1 input, 1% allowance, 16,384 frames |

Caps are in bytes, rounded down to whole frames, from one frame through 1 MiB. The bounded i16 writer requires complete frames. Exact writers copy arbitrary tails. Split modes compare framed bytes with one midpoint split when the parent has at least 4,096 frames. BPX1 competes against the existing methods on each block. Extra predictors operate only on complete 16- or 32-bit layouts. The current reader accepts every previous magic and still rejects unknown v1 tags. Strict `unpack-lossless` remains BPS1-only.

Adaptive BPL1 tries neighboring quantizer steps and larger spacings even when spacing two loses. Each channel in each selected block must pass the original peak and RMS checks. The budget denominator changes with block boundaries. The same percentage does not imply the same pointwise error. Float32 conversion now compares exact coding with two grid budgets and checks peak error. Earlier BPF1 streams remain decodable.

## Migrate without another loss

Build with `cargo build --locked --release` and add `target/release` to PATH. Use new paths and retain the master. This example verifies an exact source and its copy before publishing. The working directory must have room for the temporary decoded data.

```sh
set -eu
work=$(mktemp -d)
biosignal-codec repack 65536 < master.bps > "$work/train.bps"
biosignal-codec unpack < master.bps > "$work/source.raw"
biosignal-codec unpack-lossless < "$work/train.bps" > "$work/copy.raw"
cmp "$work/source.raw" "$work/copy.raw"
biosignal-codec index "$work/train.bps" > "$work/train.bpi"
shasum -a 256 "$work/train.bpi" "$work/copy.raw"
```

`repack` and `repack-extended` read BPS1 or BPX1, preserve the declared layout, and verify the input through its trailer. Both reject BPL1 and BPF1. Always discard partial outputs on failure. Keep the two hashes in a trusted dataset manifest, along with layout, rate, channel names, units, file identity, annotation mapping and source history. The streaming CLI does not manage a dataset catalog.

For an existing BPL1 or BPF1 without its master, keep that stream and index it directly. To freeze the reconstruction, decode to a temporary file, verify success, then pack the entire output as BPS1 and compare it byte for byte with that temporary file. Preserve the old loss metadata separately. Prior losses cannot be undone. Never infer waveform type or header offset from width alone.

## Read batches

```python
# With examples/ on PYTHONPATH. Hashes come from the trusted manifest.
from dataset import SignalDataset
from torch.utils.data import DataLoader

data = SignalDataset("train.bps", decoded_sha256, channels=2,
                     starts=frame_offsets, frames=1024,
                     index=("train.bpi", sidecar_sha256))
loader = DataLoader(data, batch_size=32, shuffle=True,
                    num_workers=2, persistent_workers=True)
```

The [dataset example](../examples/dataset.py) is for headerless interleaved little-endian i16. It opens one subprocess per worker and recording on first access. Use a main guard for spawning workers. Batches return writable arrays, in requested order. The [Python reader](../examples/windows.py) also provides `read_many([(offset, length), ...])` in bytes. Rust callers can reuse buffers through `Indexed::read_many_into`. Cross-block requests are fragmented and sorted internally so each touched block is decoded once per batch. The CLI reuses an output buffer. The decoder reuses a per-thread Zstandard context and method 2 output storage for indexed reads.

Without an index, the reader still verifies the entire file. With the optional index, it verifies the trusted sidecar digest and checks each accessed block against that index. A stale or corrupt index is an error. Rebuild it from a fully verified recording. Lazy opening does not detect corruption in unread blocks.

## Offline derivatives

[examples/layers.py](../examples/layers.py) uses NumPy and SciPy, holds whole arrays in memory and requires a **new destination directory**. It accepts headerless i16 data. These are illustrative parameters, not recommended physiological cutoffs.

```sh
uv run --with scipy python examples/layers.py adaptive input.i16 adaptive-dir --channels 2 --percent 1
uv run --with scipy python examples/layers.py curve input.i16 curve-dir --channels 2 --tolerance 2
uv run --with scipy python examples/layers.py band input.i16 band-dir --channels 2 --rate 512 --high 40 --factor 4
uv run --with scipy python examples/layers.py lift input.i16 lift-dir --channels 2
uv run --with scipy python examples/layers.py restore band-dir restored.i16
cmp input.i16 restored.i16
```

Each directory contains a manifest, a base and by default an exact correction. The script checks the component digests and recovered source digest. Corrections use modular i16 arithmetic. `--base-only` deliberately omits recovery data. Old decoders can read the component streams. The manifest and joining logic are required to recover a complete waveform.

* **Adaptive** stores a BPL1 waveform with a 256 KiB cap. Train on that base directly.
* **Curve** stores a BPS1 table of frame gaps and endpoints. Adjacent linear segments merge on a dyadic grid up to 256 frames when every source value stays within the requested absolute count tolerance. All channels share endpoints. Use `expand(meta, blob)` from the script for the approximate waveform. The table itself is not a training waveform.
* **Band** accepts an optional `--low` and required `--high` in Hz. A centered Kaiser FIR uses these as cutoff frequencies and zero extension before integer decimation. Coefficients and rates are in the manifest. The BPS1 base contains the lower-rate waveform. The correction uses repeated base frames as its prediction. The filter is offline and noncausal. Separate train and validation runs before filtering, handle edge intervals and remap labels in time. Validate the response and clipping for each channel group.
* **Lift** predicts odd samples from even neighbors, then updates the even band with adjacent detail coefficients. The exact inverse reverses the update and prediction. A half-rate base alone has no specified passband and modular arithmetic can wrap large transients.

Only adaptive accepts the −32768 missing code. Split continuous valid runs before applying the other operations. Never filter headers, event flags or annotations.

## Real recordings

Two complete 8 kHz ECG/PCG records from [EPHNOGRAM 1.0.0](https://physionet.org/content/ephnogram/1.0.0/) and one complete 128 Hz two-lead ECG from [Long Term AF 1.0.0](https://physionet.org/content/ltafdb/1.0.0/) total **153,845,760 bytes**. The [input hashes](../benchmarks/records.sha256) match the published release manifests. No raw samples are included.

![Real recording sizes and random window read times](options/real.png)

The table sums the three per-record timings. Each read column covers 384 random 4 KiB windows. The batch run used four batches of 32 per recording. Opens and reads are separate medians of three trials per recording, including CLI communication. Encoding is a single wall-clock run. Measurements used an Apple M3 Max, local files with warm OS caches and a release build. Disk caches were not flushed and ordinary system load varied. The reference executable came from commit 22925b3. BPS1, BPL1 and BPX1 use a 1 MiB cap unless specified. Stored sizes exclude optional indices.

| Profile | Stored MB | Encode s | Full open ms | Indexed open ms | Single reads ms | Batched ms |
|---|---:|---:|---:|---:|---:|---:|
| Old BPS1 | 35.615 | 2.20 | 987.0 | — | 1640.9 | — |
| BPS1 | 35.615 | 2.19 | 919.4 | 20.8 | 1448.7 | 1104.1 |
| BPS1 64 KiB | 37.878 | 1.88 | 937.5 | 21.4 | 109.2 | 102.1 |
| Split BPS1 | 35.590 | 3.32 | 922.2 | 22.3 | 1278.3 | 1003.0 |
| BPX1 | 35.491 | 5.26 | 974.9 | 23.4 | 1561.1 | 1179.9 |
| BPX1 64 KiB | 37.633 | 4.62 | 987.2 | 22.2 | 117.5 | 107.2 |
| Dense BPX1 | 35.467 | 16.56 | 962.3 | 25.3 | 1366.8 | 1084.0 |
| BPL1 1% | 23.266 | 5.94 | 963.2 | 23.1 | 1553.7 | 1184.3 |
| Adaptive 1% | 22.758 | 20.63 | 959.9 | 23.2 | 1397.0 | 1065.5 |

The 64 KiB BPS1 profile costs 6.36% more storage than the old writer. Its three sidecars total 112,875 bytes. Dense BPX1 saves 0.42% against standard BPS1. It costs much more to encode. There is little reason to migrate these particular archives for size alone.

Adaptive BPL1 saves 2.18% against ordinary BPL1 at the same declared 1% limit. The worst measured channel/block RMS percentage was 0.999982%, and the largest absolute deviation was 297 counts. Each emitted block was checked independently against the source including missing positions. Adding exact BPS1 corrections to those adaptive files takes the combined total to 48.21 MB before manifests, larger than ordinary BPS1.

### Derivative experiment

The [separate run](../benchmarks/derivatives.jsonl) used the first 4 MiB from each recording, 12 MiB total. All four reconstructions matched the source bytes. Totals include correction data and manifest. Band cutoffs were 400 Hz with factor 8 at 8 kHz and 24 Hz with factor 2 at 128 Hz. These settings test storage and reversibility only.

| Mode | Base MB | Total MB |
|---|---:|---:|
| Adaptive, 256 KiB | 2.167 | 3.700 |
| Irregular curves, two counts | 2.960 | 3.380 |
| Integer lifting | 2.356 | 4.026 |
| Filtered and downsampled | 1.226 | 4.849 |

The same excerpts converted to float32 by dividing counts by 1,000 occupied 25.166 MB raw. BPS1 and BPX1 both used 7.458 MB. BPF1 used 4.889 MB at 1% with 16,384-frame blocks and passed both error checks. These are converted samples, not native float acquisitions. No training accuracy, GPU throughput, clinical fidelity or whole-epoch speedup was measured.

## Reproduce

Obtain the three files named in the checksums from the linked releases, respecting their licenses. Place the .dat files in a single directory. Supply the previous executable separately. Run from the repository root without Python optimization so that verification assertions are enabled.

```sh
export PATH="$PWD/target/release:$PATH"
uv run --with numpy python benchmarks/real.py /data/records /path/to/old-binary > results.jsonl
uv run --with numpy python benchmarks/compatibility.py /data/records /path/to/old-binary
uv run --with scipy python benchmarks/derivatives.py /data/records
uv run --with scipy python tests/layers.py
uv run --with matplotlib python benchmarks/report.py
```

[Raw benchmark rows](../benchmarks/real.jsonl) include byte counts and per-record timings. The report script reads those checked-in rows. The [compatibility test](../benchmarks/compatibility.py) sends full historical BPS1 archives through BPX1 and back to the old reader. It also checks both versions' BPL1 and BPF1 reconstructions on excerpts.
