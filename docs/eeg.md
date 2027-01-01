# 64-channel EEG benchmarks

**Batch reads first.** On these recordings a new reader serving existing BPS1 files in batches of 32 read four-second windows 8.0× faster than the old reader serving one at a time. Repacking into 64 KiB BPS1 blocks brought that to 8.9× for 1.14% more storage, plus 14,817 bytes of indices. For single requests the same smaller blocks gave 3.6× the old throughput. Dense BPX1 saved only 0.41% over standard BPS1. Adaptive BPL1 saved 2.17% against lossless BPS1 and 0.22% against standard BPL1.

![Single and batched read times for short and four-second windows](options/eeg.png)

## Data and scope

Nine complete EDF+ recordings from [PhysioNet's EEG Motor Movement/Imagery Dataset, release 1.0.0](https://physionet.org/content/eegmmidb/1.0.0/). The selection covers the first three participants and runs 01, 03 and 04 for each, spanning baseline, movement and motor imagery. This is a small sample of short recordings at 160 Hz. It does not characterize long overnight recordings or high-rate EEG.

The [pinned checksums](../benchmarks/eeg.sha256) match the [published manifest](https://physionet.org/files/eegmmidb/1.0.0/SHA256SUMS.txt). The reader checks the EDF layout, separates the annotation channel and rearranges digital samples into interleaved little-endian i16 frames. Each count equals 1 µV in these files. All 9,512,960 samples are included, totaling 19,025,920 bytes over 929 seconds. The figures exclude EDF framing, annotations and separate event files. Retain the original EDF files and labels. Exact round trips here mean waveform bytes.

## Timing and storage

All read and open columns are milliseconds, summed across files. The indexed opening includes process startup and checking the trusted index, with block verification deferred to reads. The table shows opening times from the four-second experiment. Storage in decimal MB excludes optional sidecars.

| Profile | MB | Encode s | Open ms | Indexed ms | 0.2 s single | 0.2 s batch | 4 s single | 4 s batch |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Old BPS1 | 7.644 | 0.30 | 164.2 | — | 2086.9 | — | 2405.8 | — |
| BPS1 | 7.644 | 0.32 | 156.2 | 45.7 | 1892.9 | 280.9 | 2128.7 | 301.9 |
| 64 KiB BPS1 | 7.732 | 0.29 | 154.2 | 46.0 | 302.9 | 184.0 | 667.9 | 269.8 |
| 256 KiB BPS1 | 7.704 | 0.33 | 155.5 | 44.8 | 984.9 | 268.9 | 1267.1 | 295.4 |
| Split BPS1 | 7.641 | 0.42 | 156.0 | 46.2 | 1665.2 | 280.9 | 1902.9 | 296.1 |
| BPX1 | 7.615 | 0.60 | 162.6 | 46.7 | 2079.5 | 306.7 | 2388.2 | 325.9 |
| 64 KiB BPX1 | 7.722 | 0.61 | 158.2 | 43.4 | 319.2 | 195.7 | 704.2 | 280.1 |
| Dense BPX1 | 7.613 | 1.95 | 161.5 | 46.0 | 1858.2 | 305.1 | 2122.9 | 324.0 |
| BPL1 1% | 7.496 | 0.43 | 160.6 | 45.6 | 2071.5 | 301.1 | 2313.2 | 320.7 |
| Adaptive 1% | 7.479 | 1.15 | 161.1 | 44.1 | 2074.1 | 302.4 | 2352.1 | 319.8 |

The [runner](../benchmarks/eeg.py) uses the [same CLI harness](../benchmarks/real.py) as the cardiac experiment. Each recording receives 128 seeded random requests at each duration. Single requests use the full-scan reader. Batches of 32 use the sidecar reader and preserve sample order. Read timing excludes startup, index generation and correctness comparisons. It includes process communication and returning the bytes. Every window was compared against the decoded reference. Each measurement is the median of three trials before summing. Encoding is a single pass including CLI overhead. Apple M3 Max, release build, warm filesystem, ordinary background load. Small timing differences may be noise.

The reference is commit 22925b3. The old reader decoded all BPS1 and BPL1 outputs identically to the current reader. All lossless modes reproduced the source samples exactly. BPX1 is opt-in and requires the new reader. The standard block cap is 1 MiB. Each source here fits in just two or three standard blocks. A batch can reuse most of the recording. This explains why the results differ from the [two-channel experiment](training.md). No optimizer, GPU or model was timed.

## How much changes at a 1% limit?

| Mode | Stored MB | RMS µV | Peak µV | Channel windows above 1% | Worst window | Largest band change |
|---|---:|---:|---:|---:|---:|---:|
| Standard | 7.496 | 0.289 | 3.000 | 785 | 2.86% | 0.292% |
| Adaptive | 7.479 | 0.297 | 3.000 | 837 | 2.86% | 0.204% |
| Float | 12.437 | 0.379 | 3.812 | 1,845 | 3.34% | 0.092% |

The standard and adaptive rows are BPL1 with 1 MiB caps. The float row is BPF1 on the same recordings converted to float32 volts, using 4,096-frame blocks. The corresponding exact float32 BPS1 and BPX1 files both totaled 13.727 MB. Float errors compare against the converted float values. Retaining the native integer values and scaling on load avoids that expansion here.

The first two error columns use all samples. The [fidelity test](../benchmarks/eeg_fidelity.py) independently verifies each channel in each encoded block. It then measures RMS error divided by local standard deviation on 14,656 complete non-overlapping four-second channel windows. Partial final windows are excluded from this second calculation. A quieter window can exceed 1% even when its enclosing codec block passes. The adaptive setting saved 16,771 bytes versus standard BPL1 but increased total squared error.

For each recording, subtract each window's channel mean, apply a Hann taper, sum squared FFT magnitudes over channels and complete windows in each of 1–4, 4–8, 8–13, 13–30 and 30–45 Hz, excluding the upper edge. The final column is the largest absolute relative change across the 45 recording/band combinations. Aggregation can hide local effects. These measurements do not establish preservation of classification accuracy, individual events or phase.

## Training bases and exact recovery

| Derivative | Base MB | Total MB |
|---|---:|---:|
| Adaptive | 7.638 | 7.895 |
| Curve | 7.663 | 7.667 |
| Lift | 4.136 | 8.039 |
| Band | 3.886 | 11.717 |

The [layer experiment](../benchmarks/eeg_layers.py) used all nine recordings. Each total includes the base, correction and manifest. Every complete package restored the original digital waveform. Adaptive uses a smaller 256 KiB cap in this experiment. Curves share endpoints across all 64 channels with a two-count tolerance. They produced zero sample error here. Lifting stores a coarse half-rate base. The band experiment uses 1 and 30 Hz cutoffs and reduces the rate from 160 to 80 Hz. This base intentionally loses frequency content. A smaller base alone is not a lossless compression result.

## Reproduce

Obtain the nine listed EDF files from the linked PhysioNet release and put them in a single directory. Keep an executable built from 22925b3 separately. From the repository root run with Python assertions enabled.

```sh
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
uv run --with numpy python benchmarks/eeg.py /path/to/edf /path/to/old-binary > benchmarks/eeg.jsonl
uv run --with numpy python benchmarks/eeg_fidelity.py /path/to/edf > benchmarks/eeg_fidelity.jsonl
uv run --with scipy python benchmarks/eeg_layers.py /path/to/edf > benchmarks/eeg_layers.jsonl
uv run --with matplotlib python benchmarks/eeg_report.py
```

Per-record data are available for [timing](../benchmarks/eeg.jsonl), [fidelity](../benchmarks/eeg_fidelity.jsonl) and [layers](../benchmarks/eeg_layers.jsonl). No source recordings are included.

## Experimental cross-channel prediction

The [spatial experiment](../benchmarks/eeg_spatial.py) uses the same nine EDF files. It estimates stream sizes using actual compressed residuals and serialized predictors. This is a research prototype outside the Rust wire format. It measures size and exact reconstruction, without measuring production decoding speed.

| Maximum earlier channels per prediction | 1 MiB blocks | 64 KiB blocks |
|---|---:|---:|
| Standard BPS1 | 7,644,297 | 7,731,785 |
| 1 | 6,135,647 | 6,428,138 |
| 2 | 6,003,194 | 6,308,967 |
| 4 | 5,930,175 | 6,277,472 |
| 8 | 5,904,976 | 6,308,702 |

BPX1 method 5 uses the same first channel as a reference throughout. Here each channel predicts its temporal differences using a weighted sum of already decoded differences from earlier channels in EDF order. Greedy selection and regularized least squares run only at encoding. Each block stores one count per channel and two bytes per selected term, an index and a signed weight in units of 1/64. Predict using integer arithmetic, subtract and wrap at 16 bits, then apply BPS1 zigzag, byte planes and Zstandard level 3. The inverse adds the prediction before temporal accumulation. No prediction state crosses blocks.

All candidate payloads were decompressed and inverted byte for byte. The estimates include BPS1-equivalent framing and a fallback to the smaller legacy payload, assuming a new method tag within the existing framing. The four-reference limit saves 22.42% at 1 MiB and 18.81% at 64 KiB versus the same block size. Extra references increase dependencies and metadata. Selective channel reads may require reconstructing other channels. Test a native reader and more subjects before changing defaults.

Run with the system Zstandard library available and the release binary built. Compare against [per-record results](../benchmarks/eeg_spatial.jsonl).

```sh
uv run --with numpy python benchmarks/eeg_spatial.py /path/to/edf
```

## Native Rust spatial prediction

Use this opt-in profile when the input consists of correlated, interleaved little-endian 16-bit channels. Preserve the source until the copy is independently verified. Keep EDF headers and event data separately. These commands expect the extracted waveform bytes, never an entire EDF file.

```sh
set -eu
biosignal-codec pack-spatial 64 1048576 < eeg.i16 > eeg.bpx
biosignal-codec unpack < eeg.bpx > check.i16
cmp eeg.i16 check.i16
# Reprocess a verified two-byte BPS1 or BPX1 stream into smaller training blocks
biosignal-codec repack-spatial 65536 < archive.bps > training.bpx
# Export a standard BPS1 copy for older readers
biosignal-codec repack 65536 < training.bpx > legacy.bps
```

The [Rust implementation](../src/spatial.rs) uses [BPX1 method 7](../FORMAT.md#bpx1-method-7--spatial-prediction). Rust callers can use `encode_spatial` and `convert::repack_spatial`. The usual `decode`, `Indexed`, `unpack` and `windows` interfaces read the new streams. Existing encoders remain unchanged. Old readers cannot interpret method 7. Both directions of lossless repacking reject lossy inputs.

The [native benchmark](../examples/spatial_bench.rs) times in-memory library calls in release mode on an Apple M3 Max. Each combination uses one warmup and five timed trials per recording. Throughput divides total uncompressed bytes by summed per-record median time, in decimal MB/s. Full decode includes checksum verification and writing to a reusable vector. Encoding includes fitting, trying the standard methods and writing the complete stream. No EDF parsing, filesystem I/O, Python IPC or model training is timed.

Each read column covers 1,152 random four-second windows of all 64 channels. Each reader starts with an empty cache after opening. Open time and verification comparisons against source slices are outside the read timer. The single column uses individual requests and the batch column uses groups of 32 in the same order. These native timings are separate from the CLI measurements above.

| Profile | Stored MB | Encode MB/s | Decode MB/s | Single ms | Batch ms |
|---|---:|---:|---:|---:|---:|
| BPS1 1 MiB | 7.644 | 108.62 | 277.28 | 2000.08 | 274.76 |
| Spatial 1 MiB | 5.930 | 61.97 | 311.68 | 1767.40 | 242.19 |
| BPS1 64 KiB | 7.732 | 113.66 | 274.87 | 606.64 | 239.61 |
| Spatial 64 KiB | 6.277 | 61.49 | 330.32 | 500.89 | 198.24 |

At 1 MiB the native writer saved 22.42% and full decode throughput rose 12.4%. At 64 KiB it saved 18.81% and decode throughput rose 20.2%. Encoding took about 1.75× and 1.85× as long, respectively. All 24 large blocks and 291 of 298 small blocks used method 7. Every file size matched the four-reference prototype. These results apply to the nine recordings measured here.

The [reproduction script](../benchmarks/eeg_native.py) reads the nine pinned EDF files, verifies hashes, repacks old BPS1 streams, checks the Rust payloads against the NumPy inverse and converts the results back for decoding by the old executable. Every decoded recording and requested window must match the source. Run from the repository root with the same prerequisites as the prototype.

```sh
uv run --with numpy python benchmarks/eeg_native.py /path/to/edf /path/to/old-binary > benchmarks/eeg_native.csv
```

[Per-record timings and block counts](../benchmarks/eeg_native.csv) include the actual stream bytes and the number of blocks using method 7.

## Encoder-only Zstandard experiment

The [recompression experiment](../benchmarks/eeg_entropy.py) preserves method 7 models, block boundaries, plane order and exact sample values. It tries a second Zstandard configuration on each spatial residual buffer and keeps the original payload unless the alternative is smaller. It uses compression level 1, hashLog 15, minMatch 7 and the double-fast strategy. The intent is to spend fewer bits on short matches in noisy residuals. The decoder sees ordinary Zstandard data. Older method 7 readers need no changes.

The [paired Rust benchmark](../examples/entropy_bench.rs) alternates processing order and verifies every decoded sample and returned window. Each pass sums per-record medians of 11 timed trials after one warmup. Batch times cover 1,152 four-second windows in batches of 32, excluding open. Compare profiles within a pass because system load and CPU frequency vary. These settings were selected on the same nine files, so the results are exploratory. Extra encode time for the second compression attempt is outside the decode benchmark. The default writer remains unchanged. The tuned option below implements this configuration in Rust.

```sh
cargo build --locked --release --example entropy_bench --bin biosignal-codec
uv run --with numpy python benchmarks/eeg_entropy.py /path/to/edf
```

[Two paired passes](../benchmarks/eeg_entropy.csv) gave the following changes versus method 7 with its current level 3 encoder. Negative timing changes mean faster reads.

| Cap | Current bytes | Tuned bytes | Saved | Full decode time, passes 1 / 2 | Batch time, passes 1 / 2 |
|---|---:|---:|---:|---:|---:|
| 1 MiB | 5,930,175 | 5,746,584 | 3.10% | −2.56% / −6.14% | −2.51% / −0.05% |
| 64 KiB | 6,277,472 | 6,218,239 | 0.94% | −0.29% / −0.21% | +0.41% / −2.60% |

The 1 MiB profile is the stronger candidate for an opt-in archival encoder. The training profile's smaller benefit and mixed batch timings do not establish a speed advantage.

## Rust encoder profiles

**Use tuned for general storage.** It keeps the original method 7 syntax, compares compressed payloads and delivers most of the savings at modest additional encoding cost. Retain the original recording until you verify a new copy. Input for the first command is extracted interleaved little-endian i16, never a complete EDF container.

```sh
biosignal-codec pack-spatial 64 1048576 tuned < eeg.i16 > archive.bpx
biosignal-codec repack-spatial 65536 tuned < archive.bpx > training.bpx
biosignal-codec unpack < training.bpx > recovered.i16
cmp eeg.i16 recovered.i16
```

Append one optional argument to either spatial command. In Rust, pass a `SpatialMode` to `encode_spatial_with` or `convert::repack_spatial_with`.

| Argument | Extra work at encoding | Required reader |
|---|---|---|
| Omitted | Original spatial writer and byte selection | BPX1 method 7 |
| `tuned` | Compare the original level 3 residual payload with the double-fast configuration from the experiment | BPX1 method 7 |
| `search` | Also test dropping each reference or moving its signed coefficient by one or two integer steps. Score actual compressed channel bytes plus model cost, then compare the entire block | BPX1 method 7 |
| `ordered` | Also try a permutation starting with the channel most correlated with the others, repeatedly adding the channel most strongly linked to the selected set. Fit and refine again in this order | Updated reader with [method 8](../FORMAT.md#bpx1-method-8--spatial-prediction-in-a-permuted-channel-order) |

The encoder retains all lower-effort candidates, comparing complete payload lengths including model and permutation bytes. Ties keep the earlier choice. The search is a local heuristic. Ordered blocks restore the original channel order before checksum verification. For BPS1-only readers, use `repack 1048576` to export a standard stream. The original CLI commands and default encoder choices are unchanged.

The decoder reconstructs eight temporal samples per vector with a wrapping prefix sum on AArch64 targets with NEON enabled. Other targets and tails use scalar accumulation. All profiles below share the same decoder, so these results do not isolate the effect of SIMD.

### Measured on the same nine 64-channel recordings

| Block cap | Mode | Stored bytes | Saved vs standard spatial | Encode MB/s | Decode MB/s | Batch ms |
|---|---|---:|---:|---:|---:|---:|
| 1 MiB | Standard | 5,930,175 | — | 62.61 | 312.04 | 242.53 |
| 1 MiB | Tuned | 5,746,584 | 3.10% | 60.24 | 321.79 | 235.73 |
| 1 MiB | Search | 5,744,180 | 3.14% | 29.78 | 321.59 | 236.41 |
| 1 MiB | Ordered | 5,717,793 | 3.58% | 19.45 | 319.99 | 235.97 |
| 64 KiB | Standard | 6,277,472 | — | 62.40 | 326.47 | 203.16 |
| 64 KiB | Tuned | 6,218,239 | 0.94% | 58.81 | 330.85 | 199.86 |
| 64 KiB | Search | 6,215,600 | 0.99% | 14.16 | 327.84 | 200.25 |
| 64 KiB | Ordered | 6,157,994 | 1.90% | 7.96 | 331.65 | 198.34 |

The [native harness](../examples/spatial_profiles.rs) rotates profile order on each trial. After one warmup, it sums per-record medians of five runs. Speeds use 19,025,920 uncompressed bytes divided by elapsed time. Batch time covers 1,152 four-second reads in groups of 32 with startup excluded. All full decodes and returned windows matched the original samples. The measurements used an Apple M3 Max, release mode and in-memory buffers. Small timing differences may reflect noise. The settings were developed on these recordings. The results do not guarantee speed on other datasets or processors.

At 1 MiB, search saved only 2,404 additional bytes versus tuned while roughly doubling encode time. Ordered chose method 8 in 19 of 24 large blocks and 291 of 298 small blocks. The new reader accepted historical files. The preceding method 7 reader decoded all tuned and search files, and the original BPS1 reader verified the lossless exports of ordered files. The [validation script](../benchmarks/eeg_profiles.py) also checks an independent NumPy reconstruction.

To reproduce the [per-record CSV](../benchmarks/eeg_profiles.csv), supply the original release executable and a method 7 executable from before this change. Pass `--check-only` to skip timing.

```sh
uv run --with numpy python benchmarks/eeg_profiles.py /path/to/edf /path/to/bps1-reader /path/to/method7-reader
```

## Zstandard window and hash table search

The [window experiment](../benchmarks/eeg_windows.py) tests extra compression settings after the Rust spatial writer. Each trial retains the original spatial weights, channel order, framing and decoder. Only the Zstandard frame containing residuals can change. Keeping the original when no alternative is smaller limits storage cost. It does not guarantee a decode time limit.

Two searches use double-fast compression at level 1 with minimum match 7. Suffix 2 in the [timing CSV](../benchmarks/eeg_windows.csv) tests window logs 13, 14, 15, 16, 17 and 20 crossed with hash logs 8, 12, 16 and 19. Suffix 3 uses window logs 15, 16, 17 and 20 crossed with hash logs 7, 8, 10 and 12. These settings are powers of two. For example, window log 13 permits an 8 KiB history within a spatial block. Shorter histories can help adapt entropy coding to local channel statistics but may increase decode overhead.

The [Rust timing harness](../examples/entropy_bench.rs) rotates six variants, with one warmup and eleven measured iterations each. Results sum per-record medians on the same nine EEG inputs. Every full decode and every requested window is checked against the original. Compression search time is excluded. Testing 24 or 16 configurations per block adds offline work. These are exploratory results on the tuning set, with no production writer change.

```sh
cargo build --locked --release --example entropy_bench --bin biosignal-codec
uv run --with numpy python benchmarks/eeg_windows.py /path/to/edf
```

| Spatial profile | Additional storage saved, search 2 | Change in full decode time | Change in batch time |
|---|---:|---:|---:|
| Tuned 1 MiB | 1.57% | −0.34% | −0.05% |
| Ordered 1 MiB | 1.35% | +0.08% | −0.28% |
| Tuned 64 KiB | 0.88% | +2.55% | +2.83% |
| Ordered 64 KiB | 1.10% | +2.37% | +2.42% |

On large blocks the time differences are small enough to treat as noise. For the training copies, search 3 saved at most 0.26% and failed to improve batch time. Keep the existing 64 KiB settings when read speed is the priority.

## Additional lossless profiles

These options extend the existing Rust API and CLI. The original modes keep their previous behavior. Each option compares actual payload sizes, including headers, and keeps a smaller standard representation when the alternative loses.

| CLI mode | What it tries | Oldest required reader |
|---|---|---|
| `window` | After tuned selection, try 24 Zstandard window and hash combinations on method 7 residuals | BPX1 method 7 |
| `global` | Compare complete channel orders including original, greedy, reversed original, reversed greedy and ascending or descending delta energy. Apply window search to the best spatial payload | BPX1 method 8 |
| `joint` | Predict each spatial error from the previous two errors of that channel using learned integer coefficients | Updated reader with method 9 |
| `wavelet` | Reversible 5/3 integer lifting on spatial errors followed by Zstandard | Updated reader with method 11 |
| `ans` | Separate block-adaptive range ANS tables for low and high residual bytes | Updated reader with method 15 |
| `joint-ans` | Compete tuned, joint, ANS and joint plus ANS | Updated reader with methods 9, 15 and 16 |

Global ordering is a bounded search over whole-block costs. It does not enumerate every permutation. Joint prediction fits spatial weights first, then a two-lag autoregression per channel and block. Each error depends on the target and its references, so the second stage uses their history. Fitting is performed in the encoder. The decoder uses only integer arithmetic. These modes are independent choices, not a hierarchy in which every mode includes all previous modes.

```sh
# Exact two-byte interleaved EEG with a method 7-compatible search
biosignal-codec pack-spatial 64 1048576 window < eeg.i16 > eeg-window.bpx
# Method 8-compatible archive from an existing lossless two-byte recording
biosignal-codec repack-spatial 1048576 global < archive.bps > eeg-global.bpx
# Export to the original BPS1 format
biosignal-codec repack 1048576 < eeg-global.bpx > legacy.bps
```

All nine source hashes and extracted timing fixtures were verified. The [paired Rust benchmark](../examples/spatial_profiles.rs) uses release mode on an Apple M3 Max, rotates eight modes and takes the median of five trials after a warmup per record. The table sums medians over the nine files and divides 19,025,920 uncompressed bytes by the total time. Batch times cover 1,152 four-second, 64-channel windows, grouped in 32s. Opening the reader, disk access, preprocessing and model execution are excluded. Every full reconstruction and returned window was checked. The selected method column distinguishes actual use from fallback. The data used to choose parameters are also the benchmark data. Small timing differences may be noise.

### 1,024 KiB blocks

| Mode | Bytes | Saved vs tuned | Encode MB/s | Decode MB/s | Batch ms | Selected methods (tag × blocks) |
|---|---:|---:|---:|---:|---:|---|
| Tuned | 5,746,584 | 0.00% | 60.7 | 323.3 | 233.8 | 7 × 24 |
| Window | 5,656,349 | 1.57% | 31.5 | 322.9 | 234.4 | 7 × 24 |
| Ordered | 5,717,793 | 0.50% | 19.6 | 325.3 | 233.1 | 7 × 5, 8 × 19 |
| Global | 5,642,961 | 1.80% | 14.1 | 321.0 | 234.7 | 7 × 2, 8 × 22 |
| Joint | 5,644,117 | 1.78% | 54.8 | 242.0 | 311.6 | 9 × 24 |
| Wavelet | 5,746,584 | 0.00% | 55.6 | 321.8 | 234.0 | 7 × 24 |
| Ans | 5,746,584 | 0.00% | 45.3 | 323.3 | 234.0 | 7 × 24 |
| JointAns | 5,644,025 | 1.78% | 34.2 | 238.9 | 316.5 | 9 × 23, 16 × 1 |

### 64 KiB blocks

| Mode | Bytes | Saved vs tuned | Encode MB/s | Decode MB/s | Batch ms | Selected methods (tag × blocks) |
|---|---:|---:|---:|---:|---:|---|
| Tuned | 6,218,239 | 0.00% | 59.4 | 330.4 | 198.3 | 7 × 291, 0–2 × 7 |
| Window | 6,163,648 | 0.88% | 24.2 | 320.3 | 203.9 | 7 × 291, 0–2 × 7 |
| Ordered | 6,157,994 | 0.97% | 8.0 | 334.7 | 197.1 | 8 × 291, 0–2 × 7 |
| Global | 6,088,052 | 2.09% | 6.3 | 326.0 | 202.5 | 8 × 291, 0–2 × 7 |
| Joint | 6,135,105 | 1.34% | 53.1 | 250.0 | 264.5 | 9 × 291, 0–2 × 7 |
| Wavelet | 6,218,229 | 0.00% | 54.3 | 331.4 | 198.4 | 7 × 290, 11 × 1, 0–2 × 7 |
| Ans | 6,206,041 | 0.20% | 46.1 | 210.6 | 311.5 | 7 × 106, 15 × 185, 0–2 × 7 |
| JointAns | 6,115,009 | 1.66% | 35.3 | 170.9 | 387.8 | 9 × 84, 16 × 207, 0–2 × 7 |

### Interpretation

For existing method 7 archives, window saved 90,235 bytes on 1 MiB blocks. Decode throughput differed by about 0.1% and batched reads took 0.6 ms longer overall. Encoding took about 1.9 times as long. Global produced the smallest files at both caps, at substantially higher encoding cost. On 64 KiB blocks, ordered gave the fastest batched reads in this run. Keep tuned for fast encoding and broad method 7 compatibility.

Joint improved storage at modest encoding cost but reduced full decode throughput by about a quarter at 1 MiB. The wavelet candidate won only one small block, saving ten bytes in total. ANS won no large blocks alone and lowered throughput on small blocks. The combined predictor and ANS mode had the highest small-block batch latency. These experimental options remain opt-in.

[Raw measurements](../benchmarks/eeg_advanced.csv) · [Wire format](../FORMAT.md#additional-bpx1-residual-methods) · [Validation and benchmark script](../benchmarks/eeg_advanced.py)

To reproduce, supply the BPS1 executable from commit 22925b3 and the prior method 8 executable. The runner checks old tuned and ordered output for byte equality, tests both encoder-only extensions with the earlier reader and an independent NumPy reconstruction, and exports every new mode for the BPS1 reader. Use `--check-only` to skip timing.

```sh
uv run --with numpy python benchmarks/eeg_advanced.py /path/to/edf /path/to/bps1-reader /path/to/method8-reader > benchmarks/eeg_advanced.csv
python3 benchmarks/advanced_report.py
```

## Adaptive and packed spatial profiles

![How adaptive splitting, spatial refitting, Rice coding and reconstruction fit together](options/adaptive-eeg.svg)

Use **global at 64 KiB** for frequent training reads if storage matters.
Use **adaptive at 1 MiB** for a small archive gain with existing method 8
readers. On this dataset **packed** is worth considering when small independent
blocks and storage matter more than batch latency. The default writer is unchanged.

### How the encoder chooses

* **Adaptive boundaries.** For complete blocks of at least 512 frames, sum
  absolute wrapping first differences over channels in eight time bins.
  Consider cuts after bins 2 through 6. Try the largest adjacent change if
  it exceeds one eighth of the smaller sum. Encode both sides independently
  and keep the split only if it beats the whole block including headers.
  Splits are one level deep. A partial trailing frame stays in the unsplit path.
* **Spatial fitting and ordering.** Keep the global candidate. For two extra
  fits subtract the first sample's outer product from the regularized covariance
  matrix. That sample measures absolute level, which can swamp typical changes.
  Try both correlation order and increasing absolute deviation from the common
  average delta, computed afresh per block. Fit up to four references and
  retune the better new Zstandard candidate. The channel map restores the
  original electrode order. No reference signal, filtering or rounding of
  the output samples is required.
* **Packed residuals.** Also test Rice coding for both new channel orders.
  Store the first zigzag value literally and pick the cheapest k from 0 to 15
  for each channel. Small values use short codes. Outliers can make unary
  quotients expensive, so the existing Zstandard block remains eligible.
  Rice won 286 of 300 output blocks at 64 KiB and 5 of 26 at 1 MiB.
  See [method 23](../FORMAT.md#bpx1-method-23-opt-in-spatial-rice).
* **Decoder.** Little-endian AArch64 NEON builds handle multiples of eight
  channels by integrating eight rows and transposing 8 × 8 tiles into contiguous
  output. The previous row path covers other layouts. Portable builds and
  tails use wrapping scalar arithmetic. This also speeds up existing spatial
  files without re-encoding. The previous executable took 57.89 ms for the
  1 MiB global files versus 51.79 ms now, about 10.5% less elapsed time.

### Measurements

Same nine verified recordings as above, Apple M3 Max, release build.
Storage includes headers and checksums. Encode is one CLI pass per file
including process and pipe costs. Decode and batch are in-memory Rust
measurements, one warmup then 11 trials with rotated order, summing file
medians. Results average two runs at 64 KiB and 1 MiB and one at 16 KiB.
Batch covers 1,152 seeded four-second all-channel reads grouped by 32.
Every decoded byte and requested window was checked. This measures the
loader, excluding model training. Small timing differences vary between runs.

| Cap | Mode | Bytes | Ratio | Encode MB/s | Decode MB/s | Full ms | Batch ms |
|---|---|---:|---:|---:|---:|---:|---:|
| 1 MiB | global | 5,642,961 | 3.372× | 11.61 | 367.4 | 51.79 | 206.94 |
| 1 MiB | adaptive | 5,635,923 | 3.376× | 9.43 | 368.1 | 51.68 | 206.03 |
| 1 MiB | packed | 5,628,602 | 3.380× | 8.71 | 363.1 | 52.40 | 209.36 |
| 64 KiB | global | 6,088,052 | 3.125× | 6.05 | 347.8 | 54.71 | 196.46 |
| 64 KiB | adaptive | 6,084,061 | 3.127× | 2.46 | 342.8 | 55.51 | 200.37 |
| 64 KiB | packed | 5,823,591 | 3.267× | 2.40 | 291.7 | 65.23 | 236.16 |
| 16 KiB | standard | 7,039,732 | 2.703× | 45.11 | 309.7 | 61.43 | 192.63 |
| 16 KiB | tuned | 6,793,060 | 2.801× | 41.75 | 316.0 | 60.20 | 189.93 |

### Smaller devices

Start with `pack-spatial 64 16384 tuned` for a device running a supported
OS with Rust std, heap allocation and libzstd. At 160 Hz, 64 i16 channels
produce 20,480 bytes/s, so each full 16 KiB block spans 0.8 seconds.
Account for buffering and processing latency. Use a smaller cap if needed.
For sequential decoding, stream to a sink instead of accumulating output.
Indexed batches also need destination buffers, 2.5 MiB for the batch above.

Mac peak process RSS for S002R03 using `/usr/bin/time -l` was 4.08 MiB
encoding and 2.47 MiB decoding for 16 KiB tuned. At 64 KiB packed the
figures were 9.31 and 2.72 MiB. At 1 MiB adaptive they were 19.92 and
7.63 MiB. RSS includes runtime and libraries. It is platform dependent.
The portable build disables the explicit NEON kernels and took 59.92 ms
for 16 KiB tuned on the same Mac. Compiler vectorization and library
optimizations can still apply. No board, battery draw, thermal throttling
or real-time deadline was tested. Benchmark on the target before deployment.
Bare-metal and no-std microcontrollers would require a separate port.

### Compatibility and reproduction

Existing BPX1 and BPS1 streams remain readable. The prior method 8 executable
decoded all adaptive fixtures directly. Packed may require method 23. Export
to BPS1 with a current executable for older readers. Rebuild sidecar indexes
after repacking. Use a separate output file and check exit status before
replacing any original. Lossless repacking preserves waveform bytes and
cannot recover information discarded by previous lossy processing.

```sh
biosignal-codec repack-spatial 1048576 adaptive < old.bps > archive.bpx
biosignal-codec pack-spatial 64 65536 packed < signal.i16 > compact.bpx
biosignal-codec repack 65536 < compact.bpx > compatible.bps

cargo build --locked --release --bin biosignal-codec --example entropy_bench
uv run --with numpy python benchmarks/eeg_adaptive.py target/eeg target/ab /path/to/previous-global-reader
target/release/examples/entropy_bench target/ab global adaptive packed
EEG_SMALL=1 target/release/examples/entropy_bench target/ab standard tuned
cargo build --release --features portable --target-dir target/portable --example entropy_bench
EEG_SMALL=1 target/portable/release/examples/entropy_bench target/ab standard tuned
```

[Encoding](../benchmarks/eeg_adaptive.csv) · [Decode](../benchmarks/eeg_adaptive_decode.csv) · [Repeat](../benchmarks/eeg_adaptive_repeat.csv) · [Previous decoder](../benchmarks/eeg_before_decode.csv) · [Portable](../benchmarks/eeg_portable.csv) · [Peak RSS](../benchmarks/eeg_rss.csv)

## Device encoding and cloud archiving

For a 64-channel device at 160 Hz, start with **device at 64 KiB** if
3.2 seconds of buffering is acceptable. For 0.8 seconds use 16 KiB.
If the recorder can buffer 12.8 seconds, 256 KiB gave both the fastest
encoding and smaller uploads than tuned at that cap. These durations
exclude processing and transport. The mobile app can forward complete
files without decoding. The cloud can verify and repack them later.

```sh
biosignal-codec pack-spatial 64 65536 device < signal.i16 > upload.bpx
biosignal-codec repack-spatial 1048576 adaptive < upload.bpx > archive.bpx
biosignal-codec unpack < archive.bpx > recovered.i16
cmp signal.i16 recovered.i16
```

Use a temporary destination and check the repack exit status before publishing
the archive. Rebuild any sidecar index after repacking. To export for BPS1
consumers use `repack 65536`. Both new modes also work with
`repack-spatial` on existing lossless two-byte streams.

### What the device computes

1. **Calibrate.** Sample up to 512 time differences per channel, skipping the
   initial absolute sample. Compute integer dot products and greedily fit up
   to four earlier channels. Round weights to multiples of 1/64 and update
   previous weights after adding a reference. Only prediction is approximate.
   The exact differences from predictions are stored, including wraparound.
2. **Reuse.** Fit on the first block and every 16 blocks thereafter. If the
   payload fraction increases by over 12.5% relative to the calibration block,
   refresh on the next block. This heuristic can also respond to motion or
   noise. No block is compressed twice. Every block includes its own weights,
   so the cloud can decode it independently.
3. **Choose a transport profile.** `device` performs one Zstandard pass
   (16 KiB window, hash log 8) and emits method 7. `device-rice` emits
   method 23. It estimates the Rice width from the mean zigzag magnitude
   excluding the first literal, writes one channel at a time and skips
   Zstandard compression entirely. Both use raw method 0 if the result
   would expand, for partial frames or for at most two frames.
4. **Memory.** Scratch buffers and calibration storage are reused across
   blocks. The Rice path needs one residual row plus the block of deltas.
   The 64-channel dot product matrix takes 32 KiB. Both paths still use
   heap buffers, Rust std and a binary linked against libzstd. This is not a
   bare-metal implementation.

### Real EEG measurements

The same nine verified EEG recordings total 19,025,920 waveform bytes.
Times are medians of five in-memory Rust passes after warmup, with rotating
profile order, release build on an M3 Max. Each pass starts fresh per
recording, encodes the complete dataset and checks every decoded sample.
Peak encoder RSS is a separate macOS process measurement on S002R03.
These timings exclude radio and storage I/O. They do not measure energy,
thermal effects or latency on a specific wearable.

| Cap | Mode | Stored bytes | Ratio | Encode ms | Decode ms | Encoder RSS MiB |
|---|---|---:|---:|---:|---:|---:|
| 16 KiB | tuned | 6,793,060 | 2.801× | 407.16 | 56.28 | 4.11 |
| 16 KiB | device | 6,966,950 | 2.731× | 84.07 | 55.20 | 2.64 |
| 16 KiB | device-rice | 6,785,279 | 2.804× | 88.47 | 63.86 | 2.19 |
| 64 KiB | tuned | 6,218,239 | 3.060× | 320.96 | 53.51 | 5.14 |
| 64 KiB | device | 6,297,235 | 3.021× | 73.75 | 53.90 | 2.78 |
| 64 KiB | device-rice | 6,107,063 | 3.115× | 86.37 | 62.92 | 2.33 |
| 256 KiB | tuned | 6,062,508 | 3.138× | 338.56 | 52.47 | 5.62 |
| 256 KiB | device | 5,993,298 | 3.175× | 65.04 | 53.37 | 3.62 |
| 256 KiB | device-rice | 5,949,084 | 3.198× | 83.09 | 63.37 | 2.78 |

At 64 KiB, device reduced encoding time by 77% versus tuned while adding
1.27% to storage. Device-rice saved 1.79% versus tuned but took about
18% longer to decode. Test both on the actual recorder with the radio
enabled before choosing based on battery life.

The [verification runner](../benchmarks/eeg_device.py) needs a prior
method 23 executable and an older method 7 executable. It checks old tuned
output for byte equality, direct decoding by compatible readers, exact
migration and BPS1 export. See [native timings](../benchmarks/eeg_device.csv)
and [process memory](../benchmarks/eeg_device_rss.csv).

```sh
uv run --with numpy python benchmarks/eeg_device.py target/eeg /path/to/previous /path/to/method7
# macOS, using the interleaved fixture directory from eeg_adaptive.py
sh benchmarks/device_rss.sh target/ab
```

## Offline training and shared uploads

![Cloud calibration, recorder upload and archive expansion](options/trained.svg)

Use **ordered** with 64 KiB blocks when the recorder can buffer 3.2 seconds
of 64-channel i16 EEG at 160 Hz. On six held-out recordings, sharing this
model reduced upload bytes by 4.06% and encoder time by 12.3% versus
`device`. Decoding took 0.4 ms longer in total. The regular BPX1 version
saved 1.41% and works directly with existing method 8 readers.

### Recorder and archive workflow

```sh
# Cloud, using a prior contiguous segment of interleaved little-endian i16
biosignal-codec train-spatial 64 ordered < baseline.i16 > headset.btm

# Recorder, after the application has delivered the model
biosignal-codec pack-upload 64 65536 headset.btm < new.i16 > recording.bpt

# Cloud, after the mobile app forwards the file
biosignal-codec expand-upload < recording.bpt > archive.bpx
biosignal-codec unpack < archive.bpx > check.i16
cmp new.i16 check.i16

# Alternatively, produce the same BPX1 directly on the recorder
biosignal-codec pack-trained 64 65536 headset.btm < new.i16 > direct.bpx
cmp direct.bpx archive.bpx
```

The Rust API exposes `trained::Model::train`, `to_bytes`, `from_bytes`,
`encode` and `trained::expand`. The app handles model delivery and upload.
Keep electrode order, reference, units and sample rate consistent. The CLI
checks channel count, not electrode names. Calibrate on two or more frames
up to 16 MiB. Models stay fixed until explicitly replaced. Retrain if upload
size drifts or the montage changes. For a first recording use `device`.
The original waveform always survives a poor fit. Raw fallback bounds the
size of individual payloads, though headers still cost space.

### How the four models differ

* **Natural** fits up to four earlier channels using correlations of first
  differences, excluding the initial absolute sample. Training converts
  the coefficients to signed Q6 weights. The device applies integer
  prediction and one Zstandard pass. BPX1 method 7.
* **Ordered** starts from a highly connected electrode and adds channels
  with strong correlations to previously selected references. A permutation
  restores original electrode positions. BPX1 method 8.
* **Rice** uses the learned order. Per channel and block, compare actual
  bit costs at and around the base-2 logarithm of the mean zigzag magnitude.
  The first value is literal. This produced the smallest uploads, with more
  CPU time for both encoding and decoding. BPX1 method 23.
* **ANS** learns separate low and high residual byte frequencies in natural
  order. Each table reserves one slot per byte value for previously unseen
  symbols, distributing the remaining 3,840 slots proportionally. In this
  test the static tables cost more compute and space than ordered uploads.
  BPX1 method 15. Keep this option experimental.

**Shared metadata.** BPT1 carries one copy of the validated model per file,
including both entropy tables for ANS. The new decoder can unpack it directly.
For earlier readers, random access or archive repacking, first expand it to
BPX1. Expansion verifies the decoded waveform checksum without recompression.
Use temporary files and publish only after success. No external model is
needed for decoding either format. BPS1 consumers require an additional
`repack 65536` step. [Exact format](../FORMAT.md#trained-models-and-shared-uploads)

### Held-out EEG results

Each participant's R01 recording trained that participant's models.
Only R03 and R04 for S001–S003 contributed to measured sizes and times
(15,278,080 bytes). This tests new tasks on known participants. It does
not measure generalization to another headset, session or person.
Values are medians of five rotated in-memory passes after warmup on the
M3 Max. Each pass checked decoded samples. Upload sizes include model
headers. Timings exclude offline training, model delivery, network traffic
and disk I/O. The upload decode column measures direct unpacking.

#### 64 KiB recording blocks

| Mode | Bytes | Saved vs device | Encode ms | Decode ms |
|---|---:|---:|---:|---:|
| device | 5,065,686 | 0.00% | 59.31 | 43.50 |
| device-rice | 4,908,091 | 3.11% | 69.52 | 51.16 |
| natural | 5,026,660 | 0.77% | 53.09 | 44.25 |
| ordered | 4,994,393 | 1.41% | 52.90 | 44.06 |
| rice | 4,743,827 | 6.35% | 73.06 | 51.40 |
| ans | 5,451,728 | -7.62% | 103.85 | 91.28 |
| upload-natural | 4,906,444 | 3.14% | 51.82 | 43.59 |
| upload-ordered | 4,859,797 | 4.06% | 52.00 | 43.89 |
| upload-rice | 4,609,231 | 9.01% | 73.21 | 51.87 |
| upload-ans | 4,972,564 | 1.84% | 105.28 | 91.66 |

#### 256 KiB recording blocks

| Mode | Bytes | Saved vs device | Encode ms | Decode ms |
|---|---:|---:|---:|---:|
| device | 4,825,830 | 0.00% | 53.16 | 43.99 |
| device-rice | 4,782,329 | 0.90% | 66.40 | 50.87 |
| natural | 4,764,022 | 1.28% | 49.96 | 43.41 |
| ordered | 4,741,855 | 1.74% | 49.86 | 43.37 |
| rice | 4,611,810 | 4.43% | 74.99 | 51.60 |
| ans | 5,080,315 | -5.27% | 107.88 | 90.81 |
| upload-natural | 4,736,206 | 1.86% | 50.60 | 44.16 |
| upload-ordered | 4,710,691 | 2.39% | 50.41 | 43.90 |
| upload-rice | 4,580,646 | 5.08% | 75.48 | 51.93 |
| upload-ans | 4,966,603 | -2.92% | 107.39 | 90.78 |

At 64 KiB on S002R03, ordered upload encoding used 2.84 MiB peak process
RSS versus 2.83 MiB for device. The S002 ordered model was 644 bytes.
These are host measurements. Determine battery impact on the actual device
including model downloads, memory, radio wakeups and retransmissions.

[Timing data](../benchmarks/eeg_trained.csv) · [Memory data](../benchmarks/eeg_trained_rss.csv) · [Validation](../benchmarks/eeg_trained.py)

```sh
uv run --with numpy python benchmarks/eeg_trained.py target/eeg /path/to/previous-method23 /path/to/method7
# macOS, with the interleaved fixture directory from eeg_adaptive.py
sh benchmarks/trained_rss.sh target/ab
```

## Eco recording

**Start at 32 KiB** for short buffering and low recorder CPU time. At
64 channels and 160 Hz, that buffers 1.6 seconds of i16 data per full block.
Use 64 KiB for 3.2 seconds of buffering and a smaller upload. Keep
`ordered` for installations where method 8 is the newest available reader.

### What changes

The cloud trains four Q6 predictor sets on the calibration recording.
It compares correlation order, original order, reverse correlation order
and increasing delta energy. Each candidate gets a full pass through the
upload encoder at the requested cap. The smallest measured upload wins,
including model and block headers. This selection runs once per training
job. It makes no guarantee about later recordings. Pass the intended
recorder cap to training. Omitting it selects 65,536 bytes.

The recorder applies the supplied integer weights, up to four terms per
channel. It writes the low bytes of all zigzag residuals together, followed
by all high bytes. This groups the often-zero high bytes. The kernel writes
directly into reusable slices. Arm NEON handles eight samples at a time,
with portable arithmetic for other builds and tails. A single Zstandard
pass uses hash log 8 and an 8 KiB window at caps up to 16 KiB or at least
64 KiB. Intermediate caps use a 16 KiB window. For shared uploads the
writer borrows the compressed bytes directly. The decoder reads both
halves in place. Samples, frequency content and channel order are exact.

```text
Prediction order       A      B      C
Ordered residuals    AL AH  BL BH  CL CH
Eco residuals        AL BL CL  |  AH BH CH
                     low bytes    high bytes
```

Each letter pair denotes one channel's byte plane across all frames.
The decoder combines matching low and high bytes before inverse prediction.

### Deployment and backward compatibility

```sh
# Cloud training, then deliver only the model to the recorder
biosignal-codec train-spatial 64 eco 32768 < baseline.i16 > eco.btm
# Recorder, with the same electrode layout and units
biosignal-codec pack-upload 64 32768 eco.btm < recording.i16 > upload.bpt
# Cloud, after the mobile app forwards the file
biosignal-codec expand-upload < upload.bpt > archive.bpx
# Export for older readers
biosignal-codec repack 32768 < archive.bpx > compatible.bps
biosignal-codec unpack < compatible.bps > check.i16
cmp recording.i16 check.i16
```

For direct BPX1 recording use `pack-trained` instead of `pack-upload`.
For Rust use `trained::Model::train_eco(raw, channels, cap)`, then the
existing model serialization and encoding APIs. The new reader unpacks
Eco BPT1 directly. Expansion restores independent, indexable method 24
blocks. The **repack** step is necessary for older BPS1 readers. Check exit
status before replacing files and rebuild sidecar indexes. Previous model
types and default commands are unchanged.

### Paired results

The three R01 baseline recordings above supplied the models. The six R03
and R04 recordings supplied 15,278,080 original bytes. Each timing is the
median of nine full-dataset passes after warmup, alternating order in
release Rust on an M3 Max. Each pass checks every decoded sample. Upload
bytes include embedded models. Timings exclude training, network, disk
and archive export. Percentages compare with ordered BPT1 at the same cap.

| Cap | Ordered bytes | Eco bytes | Saved | Encode ms, ordered → Eco | Encode time saved | Decode ms, ordered → Eco |
|---|---:|---:|---:|---:|---:|---:|
| 16 KiB | 5,006,398 | 4,881,193 | 2.50% | 59.80 → 48.83 | 18.3% | 45.66 → 45.34 |
| 32 KiB | 4,944,002 | 4,840,258 | 2.10% | 55.34 → 45.09 | 18.5% | 44.13 → 43.19 |
| 64 KiB | 4,859,797 | 4,787,017 | 1.50% | 51.61 → 46.24 | 10.4% | 43.05 → 42.54 |
| 128 KiB | 4,778,512 | 4,734,275 | 0.93% | 49.24 → 46.10 | 6.4% | 42.95 → 42.07 |
| 256 KiB | 4,710,691 | 4,684,056 | 0.57% | 49.23 → 48.14 | 2.2% | 42.84 → 41.94 |

At 32 KiB both encoders measured 2.69 MiB peak macOS process RSS on
S002R03. At 64 KiB Eco measured 2.80 MiB versus 2.84 MiB. These host
figures do not establish device power consumption. Compare joules per
recorded hour on the target using the same radio and buffering policy.
The block-size settings were explored on these recordings. The data are
held out of predictor fitting but are not an independent hardware or
population validation.

[Timing results](../benchmarks/eeg_eco.csv) · [RSS results](../benchmarks/eeg_eco_rss.csv) · [Method 24](../FORMAT.md#eco-grouped-residuals-method-24)

```sh
uv run --with numpy python benchmarks/eeg_eco.py target/eeg /path/to/previous-ordered-reader /path/to/bps1-reader
# macOS, with the interleaved fixture directory from eeg_adaptive.py
sh benchmarks/eco_rss.sh target/ab
```

## Trained Huffman recording

Use **Eco** for the lowest measured encoding and decoding time. Consider
**table-ar** if reducing bytes over the recorder's wireless link justifies
more computation. At 32 KiB, table-ar sent 3.51% fewer bytes than Eco,
took 11.1% longer to encode and 69.4% longer to decode. The measurements
do not establish battery savings. Measure energy per recorded hour on the
target board with the actual radio policy.

### What changes

* **table** learns a separate Huffman codebook per channel on calibration
  data. It first performs the same ordered spatial prediction used by the
  ordered profile. For each channel it tries multiple splits between a
  prefix-coded quotient and fixed-width remainder. It chooses the lowest
  estimated bit count including full-width escapes. A floor on training
  counts keeps even rare codes within eight bits. The decoder uses a
  256-entry lookup table, reused across blocks for shared uploads.
* **table-ar** fits two additional fixed-point coefficients per channel
  offline. It predicts each spatial error from the previous two errors,
  then codes the difference with the same Huffman machinery. History resets
  per block. The first spatial error is sent literally so an absolute
  starting level cannot dominate temporal fitting.
* **Packing** uses Arm NEON on little-endian AArch64 to look up groups of
  16 small values and merge adjacent codes. Escapes, wide remainders and
  tails use portable arithmetic. The portable build disables the explicit
  NEON kernel. In a separate run at 32 KiB the portable table-ar encoder
  took 51.99 ms. Timings were close enough that this experiment does not
  demonstrate a reliable SIMD speedup.
* **Fallback** compares the complete independent block including its
  predictor and codebooks with raw storage. Incompressible blocks, partial
  frames and very short blocks can use method 0. Shared uploads include
  the model once. No external dictionary is needed for decoding.

```text
electrode deltas → spatial error → optional two-lag prediction
                                        ↓
        packed bits ← code plus remainder or escape ← zigzag
```

### Measurements on held-out recordings

Same three R01 calibrations and six R03/R04 test runs as Eco, with
15,278,080 original bytes. Each native run rotates profile order, warms
up once and takes the median of five passes. The table reports medians
across three such runs on the M3 Max. Times cover in-memory BPT1 encoding
and direct decoding, including waveform checksums. Every output was checked
against the input. Calibration, model delivery, network and filesystem I/O
are excluded. Peak process RSS is a separate macOS measurement on S002R03.

| Block cap | Profile | Upload bytes | Saved vs Eco | Encode ms | Decode ms | Encoder RSS MiB |
|---|---|---:|---:|---:|---:|---:|
| 32 KiB | eco | 4,840,258 | 0.00% | 46.72 | 46.24 | 2.70 |
| 32 KiB | table | 4,759,861 | 1.66% | 49.58 | 64.86 | 2.39 |
| 32 KiB | table-ar | 4,670,447 | 3.51% | 51.92 | 78.34 | 2.38 |
| 64 KiB | eco | 4,787,017 | 0.00% | 47.29 | 46.27 | 2.81 |
| 64 KiB | table | 4,730,689 | 1.18% | 49.71 | 64.46 | 2.47 |
| 64 KiB | table-ar | 4,640,635 | 3.06% | 52.58 | 78.73 | 2.48 |
| 1 MiB | eco | 4,572,566 | 0.00% | 49.05 | 46.04 | 6.64 |
| 1 MiB | table | 4,702,991 | -2.85% | 51.37 | 65.66 | 4.67 |
| 1 MiB | table-ar | 4,612,401 | -0.87% | 53.25 | 79.48 | 4.67 |

### Mobile repacking and cloud export

The example uses intermediate **compressed** files. Use separate temporary
destinations and publish only on success. A late checksum error invalidates
all output. The Rust API is `convert::repack_upload`. Input must be an
exact two-byte BPS1 or BPX1 stream with the model's channel count. Expand
BPT1 before repacking. Preserve electrode order, units and sample rate.

```sh
# Cloud calibration on an earlier recording
biosignal-codec train-spatial 64 table-ar < baseline.i16 > radio.btm
biosignal-codec train-spatial 64 eco 1048576 < baseline.i16 > large.btm

# Recorder
biosignal-codec pack-upload 64 32768 radio.btm < new.i16 > radio.bpt

# Optional mobile or cloud conversion
biosignal-codec expand-upload < radio.bpt > radio.bpx
biosignal-codec repack-upload 1048576 large.btm < radio.bpx > large.bpt

# Cloud export for original BPS1 readers
biosignal-codec expand-upload < large.bpt > large.bpx
biosignal-codec repack 65536 < large.bpx > compatible.bps
biosignal-codec unpack < compatible.bps > check.i16
cmp new.i16 check.i16
```

The example reduced the six files from 4,670,447 to 4,572,566 bytes
after the phone received them. For unchanged recorder work, keep 32 KiB
Eco on the recorder and repack to 1 MiB Eco on the phone. This reduces
onward traffic by 5.53% without changing the recorder-to-phone payload.
If repacking happens in the cloud, only archive size benefits. The app
must supply the models and schedule conversion. No phone app or network
service is included.

Methods 25 and 26 require updated readers. Expansion preserves their
method numbers. Use the BPS1 export above for legacy readers. Existing
Eco streams and their model bytes were verified against the pre-table
executable. The portable and native builds produced identical uploads
for all 36 table cases.

[Wire format](../FORMAT.md#trained-huffman-residuals-methods-25-and-26) ·
[Native medians](../benchmarks/eeg_tables.csv) ·
[Run 1](../benchmarks/eeg_tables_run1.csv) ·
[Run 2](../benchmarks/eeg_tables_run2.csv) ·
[Run 3](../benchmarks/eeg_tables_run3.csv) ·
[Portable](../benchmarks/eeg_tables_portable.csv) ·
[Memory](../benchmarks/eeg_tables_rss.csv)

```sh
# Each invocation verifies the pinned EDFs and produces one native run
uv run --with numpy python benchmarks/eeg_tables.py target/eeg /path/to/eco-reader /path/to/bps1-reader
# Using the waveform fixtures from eeg_adaptive.py
cargo run --release --features portable --example table_bench -- target/ab
sh benchmarks/tables_rss.sh target/ab
```

## Offline archive compression

Use `archive` for infrequently read recordings when storage is more
important than CPU time. Keep the recorder on Eco. Converting after
upload leaves recorder computation and radio bytes unchanged. Running
the conversion on the phone can reduce onward traffic but uses phone CPU.
The Rust codec provides the conversion. The application schedules it.

### Existing recording to archive

```sh
# Calibrate once using a prior segment with the same electrode layout.
biosignal-codec train-spatial 64 archive 1048576 < baseline.i16 > archive.btm

# Expand only if the existing recording is a shared BPT1 upload.
biosignal-codec expand-upload < recorder.bpt > source.bpx
# Existing lossless two-byte BPX1 or BPS1 recordings can start here.
biosignal-codec repack-upload 1048576 archive.btm < source.bpx > archive.bpt

# Restore independently indexable BPX1 blocks.
biosignal-codec expand-upload < archive.bpt > archive.bpx
# Export for readers that predate method 27.
biosignal-codec repack 65536 < archive.bpx > compatible.bps
```

For direct encoding use `pack-trained 64 1048576 archive.btm` for BPX1
or `pack-upload 64 1048576 archive.btm` for BPT1. An existing Eco model
can be reused in Rust via `trained::Model::from_bytes(&bytes)?.into_archive()?`.
New calibration uses `trained::Model::train_archive(raw, channels, cap)`.
The default archive training cap is 1 MiB. Use a matching cap for packing.
Keep originals until conversion succeeds and rebuild indexes after repacking.
An expanded archive still needs method 27 support. The final BPS1 export
is readable by the original reader.

### How it works

The same electrode order and spatial coefficients as Eco produce spatial
errors. For each block, the encoder computes channel autocorrelations and
uses Levinson–Durbin recursion to fit temporal predictors. The first
absolute sample is excluded from fitting and history. Each coefficient
is rounded to a signed byte in units of 1/64. A single order is shared
within a block, with separate coefficients for each channel.

```text
Eco spatial errors ──┬─ keep ordinary Eco payload (order 0)
                     └─ predict from 1…24 lags → compress each candidate
                                      ↓
               keep the fewest bytes including order and weights
                                      ↓
                   independent block, reset temporal history
```

Short blocks restrict the maximum order. Ties keep the earlier candidate.
Raw storage remains available when compression would expand a block.
The size ceiling applies to Eco with the same spatial model, cap and
container. Changing block sizes or models can change the result. The
decoder uses only the selected weights and reconstructs every sample
with integer arithmetic. [Method 27 specification](../FORMAT.md#archive-temporal-prediction-method-27)

### Real EEG measurements

Three participant-specific R01 baselines supplied calibration. Six R03/R04
recordings supplied 15,278,080 held-out waveform bytes. The table shows
medians of five rotated in-memory passes after warmup on an M3 Max.
Encoding and full decoding use BPT1 including its model and digest.
Batched reads use the expanded BPX1 and 768 seeded four-second requests
in groups of 32. Opening, calibration, file I/O and network time are
excluded. All decoded waveforms and requested windows matched the inputs.

| Profile | BPT1 bytes | BPX1 bytes | Encode ms | Decode ms | Batch ms |
|---|---:|---:|---:|---:|---:|
| Eco 32 KiB | 4,840,258 | 5,109,678 | 47.08 | 45.11 | 133.80 |
| Eco 1 MiB | 4,572,566 | 4,579,314 | 49.74 | 43.22 | 170.61 |
| Archive 1 MiB | 4,446,390 | 4,453,138 | 511.29 | 67.09 | 265.27 |

Archive reduced BPT1 size by 8.14% from the recorder and 2.76% from
1 MiB Eco. Only the latter isolates the temporal search. The 18 blocks
selected orders 7 through 14, with order 13 most frequent (four blocks).
Compared with 1 MiB Eco, encoding took 10.28× as long and both decode
and batched reads took about 55% longer. Prefer a separate Eco training
copy for repeated window access. Device power was not measured.

[Benchmark data](../benchmarks/eeg_archive.csv) · [Rust timing harness](../examples/archive_bench.rs) · [Compatibility checks](../benchmarks/eeg_archive.py)

```sh
uv run --with numpy python benchmarks/eeg_archive.py target/eeg /path/to/previous-eco-reader /path/to/bps1-reader
```
