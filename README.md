# biosignal-codec

[![Tests](https://github.com/vzeman/biosignal-codec/actions/workflows/test.yml/badge.svg)](https://github.com/vzeman/biosignal-codec/actions/workflows/test.yml)
[![License MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A lossless Rust library and command-line tool for multichannel sensor recordings. Compress raw interleaved samples, restore the original bytes, or open a recording once and read windows for training from Rust or Python.

Across **177 waveform files** from two PhysioNet collections, BPS1 reduced 24.52 GB to 7.68 GB. Every decoded recording matched its original bytes and the release SHA-256 manifest.

| Complete waveform collection | Files | Original | BPS1 | Ratio | Saved |
|---|---:|---:|---:|---:|---:|
| [Auricle](https://physionet.org/content/auricle/1.0.0/) · motion, cardiovascular signals, sound and respiration | 108 | 16.50 GB | 5.58 GB | 2.96× | 66.2% |
| [EPHNOGRAM](https://physionet.org/content/ephnogram/1.0.0/) · ECG and heart sounds | 69 | 8.02 GB | 2.10 GB | 3.81× | 73.8% |

The [full byte counts](benchmarks/full.jsonl) cover the WFDB `.dat` files only. Keep the matching headers, annotations and licenses. No recordings are distributed here.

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
biosignal-codec = { git = "https://github.com/vzeman/biosignal-codec", tag = "v0.1.0" }
```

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
