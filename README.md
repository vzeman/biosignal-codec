# biosignal-codec

[![Tests](https://github.com/vzeman/biosignal-codec/actions/workflows/test.yml/badge.svg)](https://github.com/vzeman/biosignal-codec/actions/workflows/test.yml)
[![License MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A Rust library and command-line tool for multichannel sensor recordings. Compress raw interleaved samples, restore the original bytes, or open a recording once and read windows for training from Rust or Python.

**[Rust and CLI reference for every option](docs/usage.md)** · **[Training, migration and real-data benchmarks](docs/training.md)** · [64-channel EEG benchmarks](docs/eeg.md) · [Illustrated algorithm guide](docs/options.md) · [Wire format](FORMAT.md) · [Benchmark index and reproduction](benchmarks/README.md)

Use `pack` for standard BPS1, `repack 65536` for a seekable BPS1 training copy of an existing lossless stream, or `pack-adaptive` for bounded i16 compression. The experimental BPX1 modes require the updated reader.

For correlated 16-bit channels, [Rust spatial prediction](docs/eeg.md#native-rust-spatial-prediction) reduced lossless size by **22.4%** versus standard BPS1 on nine 64-channel EEG recordings. Use `pack-spatial 64 1048576` on interleaved i16 samples or `repack-spatial 1048576` on an existing two-byte lossless stream. Both write BPX1 and require a method 7 reader. The default writer remains BPS1.

For slightly smaller lossless files with the same method 7 decoder, append `tuned` to either spatial command. On these EEG recordings it saved another 3.10% with 1 MiB blocks. See [Rust profile measurements and compatibility](docs/eeg.md#rust-encoder-profiles) before using `search` or `ordered`.

For offline compression, [additional spatial profiles](docs/eeg.md#additional-lossless-profiles) include `window` (method 7), `global` (method 8), and experimental temporal, wavelet and rANS modes. On the same EEG recordings, `window` saved 1.57% over `tuned` at 1 MiB with similar decode speed and nearly twice the encoding time.

[Adaptive and packed EEG profiles](docs/eeg.md#adaptive-and-packed-spatial-profiles) add lossless block splitting and channel refitting. Use `adaptive` for method 8 compatibility. At 64 KiB, `packed` saved 4.34% over `global` with about 20% longer batch reads and may require a method 23 reader. For low-power recording, try [device encoding and cloud archiving](docs/eeg.md#device-encoding-and-cloud-archiving). At 64 KiB, `pack-spatial 64 65536 device` encoded 4.35× faster than `tuned` on the test Mac with 1.27% larger files. The optional `device-rice` profile needs a method 23 reader.

[Offline training and shared uploads](docs/eeg.md#offline-training-and-shared-uploads) let the recorder reuse a model from a previous recording. On held-out EEG at 64 KiB, ordered uploads saved 4.06% in bytes and 12.3% in encoding time versus `device`. Use `pack-trained` for direct BPX1 compatibility or `pack-upload` with `expand-upload` in the cloud.

[Eco recording](docs/eeg.md#eco-recording) groups residual bytes and chooses an electrode order offline. At 32 KiB it reduced upload size by 2.10% and encoding time by 18.5% versus ordered uploads on the same six EEG recordings. Eco requires a method 24 reader or a cloud export to BPS1.

[Trained Huffman recording](docs/eeg.md#trained-huffman-recording) adds optional `table` and `table-ar` models. At 32 KiB, `table-ar` reduced upload size by 3.51% versus Eco with longer encode and decode times. Use `repack-upload` to change the model and block size on a phone or server.

[Offline archive compression](docs/eeg.md#offline-archive-compression) tries up to 24 temporal lags per block. It saved 2.76% over 1 MiB Eco on six recordings, with about 10× the encoding time and 55% longer decoding. Keep Eco for acquisition and frequent reads. Archive is opt-in and requires a method 27 reader or legacy export.

Across **177 waveform files** from two PhysioNet collections, BPS1 reduced 24.52 GB to 7.68 GB. Every decoded recording matched its original bytes and the release SHA-256 manifest.

| Complete waveform collection | Files | Original | BPS1 | Ratio | Saved |
|---|---:|---:|---:|---:|---:|
| [Auricle](https://physionet.org/content/auricle/1.0.0/) · motion, cardiovascular signals, sound and respiration | 108 | 16.50 GB | 5.58 GB | 2.96× | 66.2% |
| [EPHNOGRAM](https://physionet.org/content/ephnogram/1.0.0/) · ECG and heart sounds | 69 | 8.02 GB | 2.10 GB | 3.81× | 73.8% |

The [full byte counts](benchmarks/full.jsonl) cover the WFDB `.dat` files only. Keep the matching headers, annotations and licenses. No recordings are distributed here.

## How compression works

![Lossless example showing eight samples, their differences, zigzag codes and two byte planes. Seven high bytes are zero.](docs/00-lossless.png)

The lossless path groups similar bytes. Decoding reassembles the words, reverses zigzag coding, then adds the differences back together. The original waveform is recovered exactly.

![A synthetic ECG peak with original samples and a linear fit through every sixth sample.](docs/01-spline.png)

With a loss budget, the i16 encoder can store selected points called **knots** and reconstruct intermediate samples by linear interpolation. The actual codec selected a six-sample spacing for this synthetic example. A noisier signal may need every sample.

### How the error is computed

![One synthetic beat with the reconstructed waveform overlaid. The magnified residual below shows differences hidden at the original scale. The full block has 0.445 percent error.](docs/02-error.png)

For each channel, subtract each original sample from its reconstruction. Square those differences, average them, and take the square root. Divide by the population standard deviation of the original samples in that block, then multiply by 100.

$$
E = 100 \sqrt{\frac{\sum_i (\hat{x}_i - x_i)^2}{\sum_i (x_i - \bar{x})^2}}
$$

In this example, the RMS difference is 11.473 counts and the original standard deviation is 2,577.15 counts. The resulting **0.445%** passes the **0.5%** limit. A constant channel has no variation, so the encoder keeps it exact. The i16 encoder also checks the largest absolute deviation. The updated float32 encoder also checks peak error. Historical BPF1 encoders checked RMS alone.

[Regenerate the figures](benchmarks/visuals.py) with `cargo build --release --locked` and `python3 benchmarks/visuals.py` from the repository root with NumPy and Matplotlib installed. The traces are synthetic. The comparison below uses published aggregate measurements.

## Install

Use stable Rust with Cargo and a system installation of libzstd. On macOS use `brew install zstd`. On Debian or Ubuntu use `sudo apt install libzstd-dev zstd`. For a custom library location set `ZSTD_LIB_DIR` to its directory.

```sh
git clone https://github.com/vzeman/biosignal-codec.git
cd biosignal-codec
cargo install --locked --path .
cargo run --release --example record
python3 examples/windows.py
```

Include the library in another Rust project with this entry under `[dependencies]`.

```toml
biosignal-codec = { git = "https://github.com/vzeman/biosignal-codec", branch = "main" }
```

## Convert a lossless recording

For a BPS1 file made with `pack 2 CHANNELS` containing raw signed little-endian i16 samples, convert without a raw temporary file. Write to a **different path** and discard partial output on any error.

```sh
biosignal-codec convert-i16 0.5 < recording.dat.bps > smaller.bps
biosignal-codec unpack < smaller.bps > reconstructed.dat
biosignal-codec windows smaller.bps
```

For interleaved little-endian float32 recordings made with `pack 4 CHANNELS`, use `convert-f32 0.5 15360` to bound the error separately for each channel every 15,360 frames. At 512 Hz that covers 30 seconds. The limit is centered RMS error as a percentage of the original standard deviation within each block. The current encoder caps peak error at four times the allowed RMS error. Neither check guarantees model accuracy. Smaller files are not guaranteed.

Both conversions read channels from BPS1 and reject previously lossy streams. The caller must know the sample type. Never apply waveform conversion directly to opaque files such as ZIP, labels, or WAV headers. For a known exact header followed exclusively by float32 frames, `convert-f32-payload 0.5 FRAMES CHANNELS PREFIX_BYTES` preserves the prefix verbatim. Check the original file layout independently.

Rust callers can use `convert::i16` or `convert::f32` with 50 basis points. Use `decode` for all formats. Expand BPT1 with `trained::expand` before using `Indexed::open`. Use `decode_lossless` and `unpack-lossless` for strict BPS1 input. Check `loss_basis_points()` on an index to inspect provenance. Neither a loss setting nor a filename extension is needed to read the output.

## Compress and verify

For a two-channel recording with signed 16-bit samples, use 2 bytes per word and 2 channels. Use fresh output filenames. Shell redirection overwrites existing files.

```sh
biosignal-codec pack 2 2 < recording.dat > recording.dat.bps
biosignal-codec unpack < recording.dat.bps > restored.dat && cmp recording.dat restored.dat
```

Keep the original until the command succeeds and backups are in place. The decoder verifies the checksum at the end. Discard all output on error. BPS1 provides no encryption or authentication. Apply appropriate access controls to recordings.

| Input | Width | Channels |
|---|---:|---:|
| One 16-bit ECG lead or mono PCM | 2 | 1 |
| Three-axis 16-bit accelerometer | 2 | 3 |
| Eight channels of 32-bit samples | 4 | 8 |
| Packed WFDB 212, two 12-bit samples per triplet | 3 | 1 per channel pair |
| Text, unfamiliar headers, arbitrary bytes | 1 | 1 |

Hints affect compression efficiency. Every valid layout preserves all bits including floating-point representations, padding and missing-value codes. Formats with separate headers, gain factors, timestamps or metadata still need their normal readers. Already compressed archives may grow slightly.

## Optional bounded loss for i16 signals

Use BPL1 for disposable waveform copies when an explicit error budget is acceptable. Keep source archives lossless when exact reproduction matters. From v0.3, decode and indexed reads detect the format automatically. None of these formats encrypts data.

```sh
# Two signed little-endian i16 channels, at most 1% centered RMS error
biosignal-codec pack-lossy-i16 2 1 < samples.i16 > preview.bpl
biosignal-codec unpack < preview.bpl > reconstructed.i16
# Disable splines and allow at most 0.5% error
biosignal-codec quantize-i16 2 0.5 < samples.i16 > quantized.bpl
cargo run --release --example lossy
```

The last argument is **loss percent**, from 0 to 100 in steps of 0.01. In Rust, [lossy::encode](src/lossy.rs) takes basis points, so 100 means 1%. Use [Indexed::open_lossy](examples/lossy.rs) or `windows-lossy FILE` for random access. The checksum identifies reconstructed bytes.

For each channel within each block, the error is the RMS difference divided by the original signal’s population standard deviation. At 1%, RMS error cannot exceed 0.01 standard deviations, and absolute error at any sample cannot exceed 0.04 standard deviations. Constant channels and the −32768 missing code are preserved exactly. The encoder tries sample quantization, piecewise linear splines and exact coding. Only candidates passing both checks can win. See [format details](FORMAT.md#optional-bpl1-waveform-format).

This is a waveform error bound. It gives no guarantee about diagnostic accuracy, individual peaks, or performance on short windows. Keep metadata, event labels, timestamps, packed samples and container headers exact. Use only the dedicated float32 path for float32 waveforms. Do not repeatedly recompress reconstructed signals, as errors can accumulate.

### Measured 1% loss limit

![At a 1 percent limit, measured savings versus lossless encoding were 66.0 percent for wrist exercise, 52.2 percent for EPHNOGRAM and 1.9 percent for Long Term AF.](docs/03-benchmark.png)

Nine complete signed i16 waveform files, three per collection. Decimal MB. Savings use the current lossless BPS1 size as the denominator. The rounding-only column disables splines. The last column is the highest measured centered RMS error over all channels and blocks.

| Source | Raw MB | BPS1 MB | Rounding only MB | BPL1 MB | Extra saved | Worst error |
|---|---:|---:|---:|---:|---:|---:|
| [Wrist exercise](https://physionet.org/content/wrist/1.0.0/) | 13.486 | 8.037 | 2.746 | 2.734 | 66.0% | 0.994% |
| [Long Term AF](https://physionet.org/content/ltafdb/1.0.0/) | 121.283 | 37.138 | 36.447 | 36.447 | 1.9% | 0.998% |
| [EPHNOGRAM](https://physionet.org/content/ephnogram/1.0.0/) | 116.160 | 23.531 | 12.662 | 11.249 | 52.2% | 0.991% |
| **Total** | **250.929** | **68.706** | **51.855** | **50.430** | **26.6%** | **0.998%** |

The separate channel runs below reuse the same files. Do not add these rows to the totals. Counts are digital sample units, which vary by recording. Splines reduced the EPHNOGRAM ECG size by 28.3% relative to rounding alone. For long-term ECG 221 of 234 channel blocks remained exact. Savings depend strongly on sampling rate and amplitude resolution.

| Extracted signal | BPS1 MB | BPL1 MB | Extra saved | Largest absolute error in counts |
|---|---:|---:|---:|---:|
| EPHNOGRAM ECG | 10.103 | 3.126 | 69.1% | 202 |
| EPHNOGRAM heart sound | 13.201 | 8.137 | 38.4% | 250 |
| Wrist study chest ECG | 0.627 | 0.213 | 66.0% | 110 |
| Wrist PPG | 0.579 | 0.156 | 73.0% | 133 |
| Wrist gyroscope | 1.648 | 0.412 | 75.0% | 160 |
| Wrist low-noise acceleration | 1.691 | 0.510 | 69.8% | 130 |

To reproduce with Python 3.11+ and NumPy, place the extracted release roots under `wrist/`, `ltaf/`, and `ephnogram/`. The [benchmark](benchmarks/lossy.py) reads the first three sorted WFDB headers per directory and accepts paired .dat or .dat.bps files. It decodes both variants and independently checks the bounds against original samples. The [aggregate results](benchmarks/lossy.jsonl) include byte counts and channel-block counts in the order exact mode, quantized samples, splines.

```sh
cargo build --locked --release
python3 benchmarks/lossy.py /path/to/collections --loss 1
```

## Training and random access

```rust
use biosignal_codec::Indexed;
use std::{fs::File, io::BufReader};

fn main() -> std::io::Result<()> {
    let mut rec = Indexed::open(BufReader::new(File::open("recording.dat.bps")?))?;
    let mut window = vec![0; 1_000 * 4]; // 1,000 frames, two i16 channels
    rec.read_at(2_500 * 4, &mut window)?;
    Ok(())
}
```

Opening a recording verifies it once and builds a compact in-memory block index. Subsequent reads decode just the blocks touched and cache the last one. Group batches by recording, reuse the reader and order neighboring windows together. Each worker needs its own reader. The initial scan may dominate if only one tiny window is needed.

- [Rust round trip](examples/record.rs) generates synthetic data and checks indexed reads.
- [Python reader](examples/windows.py) keeps a subprocess open, checks a trusted SHA-256 and reads byte ranges. With NumPy, use `np.frombuffer(data, dtype="<i2").reshape(-1, 2)` for the two-channel example. Copy before in-place augmentation.
- [Format and protocol](FORMAT.md) describes the on-disk bytes and CLI for other languages.

## Compression benchmarks

First three files per collection, sorted by relative path. Decimal MB, sums across files. The comparison uses whole-file Zstandard level 3 without a checksum. BPS1 uses independent blocks and includes a SHA-256 trailer. Ratios divide original bytes by BPS1 bytes. These small samples are illustrative and can differ substantially from full-collection results.

| Source and signal | Original MB | Zstd MB | BPS1 MB | Ratio | Saved |
|---|---:|---:|---:|---:|---:|
| [EPHNOGRAM](https://physionet.org/content/ephnogram/1.0.0/) · ECG + PCG | 116.16 | 67.30 | 23.53 | 4.94× | 79.7% |
| [Sleep-Accel](https://physionet.org/content/sleep-accel/1.0.0/) · wrist motion text | 209.44 | 60.85 | 60.00 | 3.49× | 71.4% |
| [Long Term AF](https://physionet.org/content/ltafdb/1.0.0/) · two ECG leads | 121.28 | 58.01 | 37.14 | 3.27× | 69.4% |
| [Auricle](https://physionet.org/content/auricle/1.0.0/) · multimodal | 474.61 | 241.54 | 158.87 | 2.99× | 66.5% |
| [Pulse Transit Time](https://physionet.org/content/pulse-transit-time-ppg/1.0.0/) · packed ECG, PPG and motion | 19.67 | 13.78 | 9.70 | 2.03× | 50.7% |
| [Wrist exercise](https://physionet.org/content/wrist/1.0.0/) · PPG, ECG and motion | 13.49 | 12.86 | 8.04 | 1.68× | 40.4% |

The largest gains over ordinary Zstandard here came from interleaved binary signals. For text the difference was small. Check [exact byte counts](benchmarks/results.jsonl) before extrapolating.

### Reproduce

Obtain the release from the linked source under its license and cite the authors. Use the extracted release root with the original directory layout. The [benchmark](benchmarks/measure.py) reads local files only, keeps one recording and intermediate buffers in memory, compares decoded bytes, and outputs aggregate JSON. Sleep-Accel uses motion text, other collections use WFDB data. The measured system used Apple silicon and Zstandard 1.6.0. Versions can change encoded sizes.

```sh
cargo build --locked --release
python3 benchmarks/measure.py wrist /path/to/wrist/1.0.0
python3 benchmarks/measure.py auricle /path/to/auricle/1.0.0 --count 108
python3 benchmarks/measure.py ephnogram /path/to/ephnogram/1.0.0 --count 69
```

## Contributing

Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test --release`. Include synthetic regression tests for layout changes. Report aggregate sizes, sampling rules and platform details for new benchmarks. Keep real recordings, identifiers and private paths out of issues and pull requests.

[MIT license](LICENSE). Dataset and dependency licenses apply separately.
