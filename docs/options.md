# Faster training and better compression

> **Implementation update.** See the [current commands, compatibility table and real measurements](training.md). This illustrated design review describes the original baseline. The new implementation uses a one-level split search, dyadic irregular knots, and optional BPX1. More elaborate alternatives below remain design ideas.

Design review of [v0.3.0 source at 22925b3](https://github.com/vzeman/biosignal-codec/tree/22925b31ce0e3608b299187ee5aaa1bcfe02c6aa). The [wire specification](../FORMAT.md) remains authoritative. The experiments below use the existing codec. Proposed options are design choices, not new CLI switches.

**Start with the reader.** Group reads within each batch and reuse a verified index. For small random windows, try a separate BPS1 copy with smaller blocks. For better lossless compression, test a second difference against the current predictor on every block. For a known training task, evaluate adaptive curves and band selection on a disposable derivative.

| Goal | First experiment | Can today's reader recover the intended data? |
|---|---|---|
| Keep existing files untouched | [Batch requests](#1-batch-requests), [reuse verification](#2-reuse-verification), [speed up decoding](#3-speed-up-decoding) | Yes. A side index requires new reader code to benefit |
| Seek faster after repacking | [Change block lengths](#4-change-block-lengths) | Yes, exact BPS1 |
| Improve compression at a fixed error limit | [Adapt knot spacing](#5-adapt-knot-spacing) | Yes for regular spacing per BPL1 block. Irregular knots need new syntax |
| Preserve all original bits in fewer bytes | [Predictors](#6-choose-a-predictor), [exact corrections](#7-store-the-correction), [packed residuals](#8-pack-small-residuals), [float XOR](#9-handle-float32-separately) | New prediction or packing syntax needs a new reader |
| Store only a selected frequency band | [Filter and resample](#10-select-a-frequency-band) | Can store the derivative in BPS1. Its source is recoverable only if retained or supplemented |
| Reprocess existing archives | [Migration](#11-reprocess-existing-recordings) | Yes, to the precision available in each source |

## What the repository already does

* [BPS1](../src/lib.rs) tries verbatim, Zstandard level 3 and first differences followed by zigzag, channel/byte separation and Zstandard. It chooses the shortest payload for the **whole block**. Each block resets predictors. The encoder normally fills almost 1 MiB, even when a training window needs very little. Width and channel count are layout hints. They cannot establish sample type, units, sampling frequency or the location of a container payload.
* [BPL1](../src/lossy.rs) already adapts by channel. In method 3 one channel can be exact while another uses quantization or regularly spaced linear interpolation. The spacing and step stay fixed across that channel's block. The encoder compares the combined payload with lossless methods. It preserves −32768 as missing and disables interpolation for the entire channel block if even one value is missing. Confirm that convention before interpreting ordinary signed ADC data.
* [BPF1](../src/convert.rs) rounds finite float32 values on a power-of-two grid, then uses methods 0–2. The caller can set frames per block and preserve an exact prefix. A single nonfinite value exempts its channel in that block. The error check covers centered RMS only. The prefix length is not separately declared in the stream. Retain the application schema.
* [The CLI](../src/main.rs) autodetects all three via `unpack` and `windows`. The latter returns length and decoded digest but no format or loss field. For an exact archive enforce the expected magic, layout and trusted source digest before training. `unpack-lossless` requires BPS1. `windows-lossy` is BPL1-specific.

The [complete lossless runs](../benchmarks/full.jsonl) cover 177 files. The [1% i16 experiment](../benchmarks/lossy.jsonl) covers **three files per collection**. Relative to rounding alone, splines saved about 11.2% on EPHNOGRAM, 0.42% on wrist and zero on Long Term AF. On the latter, 221 of 234 channel blocks stayed exact. A higher-order curve is therefore a poor universal default. First determine whether the constraint is integer resolution, noise, missing samples, a sharp event or the cost of storing the model.

## 1. Batch requests

![Seven scattered requests need seven decodes in the example, or three when grouped.](options/batch.png)

The [Python example](../examples/windows.py) keeps a process alive but sends one text request and receives one binary response at a time. [Indexed::read_at](../src/lib.rs) retains only the last decoded block. Alternating between two blocks evicts the one needed next.

**Available now.** Draw the batch normally. Attach each request's original position, group by recording, sort by byte offset, read, then restore order before augmentation and collation. Keep random augmentation seeds attached to sample IDs. For adjacent requests, coalesce ranges up to the 16 MiB CLI limit when the gaps are small. Sorting across an epoch can change training statistics. Restrict reordering to physical reads within already chosen batches.

**Proposed API.** Implement `read_many_into(requests, destination)`. Split windows at block boundaries, group fragments by block, verify and decode each distinct block once, then scatter copies into destination slices. This handles overlapping windows that straddle the same two blocks. Reject overflow and out-of-range destinations before writing. A [PyTorch batched dataset hook](https://docs.pytorch.org/docs/stable/data.html#torch.utils.data.Dataset) can submit a whole batch. Keep worker-owned handles and a byte-limited cache. Count memory across workers, recordings and prefetched batches. Benchmark the simple sorted version before adding an FFI binding.

## 2. Reuse verification

![Initial verification saves block digests. Later workers check a trusted index and verify touched blocks.](options/index.png)

`Indexed::open` decompresses every block and computes both a block digest and the stream digest on each open. This is valuable for ingestion. It can dominate training when many workers read only a few windows per recording.

**Proposed optional sidecar.** After a successful full scan, atomically store format, exact header, layout, loss declaration, decoded size and digest, compressed file identity and length, and each block's compressed offset, stored span, decoded start, decoded length and decoded digest. Bind the sidecar digest and immutable object version to a trusted dataset manifest. A file path, modification time or digest supplied by the same untrusted sidecar is insufficient.

On open validate the binding, header, ranges, contiguity, limits and trailer identity. On a miss verify the block's framing and decoded digest before serving it. Fall back to the full scan on a missing or stale index. Reject corrupt data. Without reliable object identity, checking the compressed file hash still costs a full compressed read. Lazy verification cannot detect corruption in untouched blocks immediately. Preserve strict full verification as the default. Old readers ignore the sidecar.

## 3. Speed up decoding

![A method 2 block passes through Zstandard, unzigzag and per-channel accumulation into the batch.](options/decode.png)

The generic transform clones its input to preserve an incomplete tail, reconstructs each word byte by byte, and writes strided output. BPL1 additionally materializes transformed bytes, knots and interpolated samples. The CLI allocates an output vector per request. Profile these stages independently of I/O and checksum time.

1. Reuse compressed, decompressed and output buffers and a Zstandard decompression context per worker. Preserve exact length checks. Copy only the incomplete tail on the specialized path.
2. Specialize widths 2 and 4. Read contiguous byte planes, undo zigzag, accumulate with wrapping arithmetic and interleave in small tiles. Benchmark scalar specialization before SIMD. A vector prefix sum needs the preceding vector's last value as carry. Reset at each channel and block.
3. For BPL1, emit directly into the destination with the specified tie rounding, final short interval, sentinel and saturation rules. Compare optimized output byte for byte with the scalar decoder. For channel subsets, method 3 has separate compressed channels, but the current block digest requires the full reconstruction. Selective verification would require trusted per-channel digests. Method 2 has one compressed payload.
4. Benchmark parallel block decode across independent requests. Avoid multiplying internal threads by the loader worker count. Measure both full verification and steady-state throughput.

## 4. Change block lengths

![Measured random and sorted read times alongside the compressed size of three BPS1 configurations.](options/blocks.png)

[Run data](../benchmarks/training.csv) from an Apple M3 Max, Rust 1.94.1, release mode. The [benchmark](../examples/training.rs) generates 8 MiB of eight interleaved i16 sinusoids with small deterministic noise. Each trial reads the same 256 random 1,024-frame windows (16 KiB each). Sorted runs reorder within groups of 64. Times are medians of three trials with a fresh in-memory reader per order. Opening is timed separately. Read times include block verification, copies and comparison with source slices. No disk, Python, augmentation, GPU or model time is included.

| Block cap | Stored bytes | Open ms | Random ms | Sorted ms |
|---:|---:|---:|---:|---:|
| 1 MiB | 4,300,895 | 49.23 | 870.23 | 126.54 |
| 256 KiB | 4,370,409 | 48.58 | 250.25 | 108.25 |
| 64 KiB | 4,395,243 | 48.28 | 75.26 | 58.91 |

At 64 KiB random reads took about 11.6× less time for 2.2% more bytes. Sorting alone sped up the 1 MiB case by 6.9×. The smaller blocks barely changed full-scan time. These effects overlap. Do not multiply the speedups or extrapolate them to training throughput.

**Why it works.** With uniform random starts, cold cache and block length B, a window of W bytes touches roughly 1 + W/B blocks, so about B + W bytes are decoded. A 16 KiB window costs roughly 65 times its own size at 1 MiB versus 5 times at 64 KiB. Alignment, reuse, partial final blocks and disk latency change this estimate. Sequential workloads may favor larger blocks.

**Adaptive policy.** Start with caps of 4, 8 and 16 typical windows, rounded down to whole frames and limited to 1 MiB. Compare with the current cap. On each candidate region, try keeping it intact or splitting near a gap, step in variance or change in prediction error. Use actual payload sizes including nine bytes of framing per block. Penalize expected decode time using the observed window trace. For example, minimize stored bytes subject to a p95 batch latency target. Limit split depth and keep the unsplit candidate. A pure size objective can reject every split.

BPS1 already permits these lengths. The experiment joins independently encoded block lists under one header and one whole-stream trailer. Never concatenate complete streams. A production encoder should expose a frame cap and stream the blocks directly.

## 5. Adapt knot spacing

![A long straight segment needs few knots, while a brief peak needs many.](options/knots.png)

A useful function is a straight line between two stored samples. Its duration becomes a decision made by the encoder. On quiet runs a line may cover hundreds of samples. Near a sharp event the encoder can use one sample per knot or switch to exact coding.

**Improve BPL1 without changing its decoder.** The current search tries step 1 and up to two steps derived from the allowed RMS, then a short list of spacings. It stops after spacing 2 if spacing 1 is still the smallest. A spacing of 2 that loses on byte count does not prove that spacing 3 or 4 will lose. At zero integer error allowance the search also skips potentially exact straight-line fits.

* Try nearby integer steps and a few larger spacings even when spacing 2 loses. Include the current winner. Use early rejection on accumulated squared error and peak error. Compare actual compressed lengths, including the eight-byte channel header. For equal size prefer smaller error.
* Split blocks at changes in curvature, noise or missing runs. Each child can use a different regular spacing per channel with existing method 3. Shared boundaries mean one restless channel can force extra headers on every other channel. A minimal split can cost more than it saves.
* Recompute both bounds on **each actual child** and also check fixed reference windows. [The existing checker](../benchmarks/lossy.py) assumes maximal blocks. Parse actual N values when testing adaptive streams. A changed variance denominator can make the same percentage permit very different absolute errors. Keep the missing mask exact and force constant regions to reconstruct exactly.

**Irregular knots in a future format.** Store a first value, positive frame gaps and quantized endpoint differences. Define maximum gaps, endpoint coverage, tie rounding, overflow bounds and a missing-run representation. Reset at each seek block. Try endpoint lengths 1, 2, 4, 8, … plus detected changes and the last valid sample. Simulate the exact decoder for each candidate. A single failed endpoint does not rule out a better later endpoint.

For a bounded search, treat candidate endpoints as nodes. The cost of an edge is the encoded gap, endpoint and any correction, plus a penalty proportional to squared error. Disallow edges that break a hard peak limit. Keep a few lowest-cost paths per endpoint and vary the penalty to meet the RMS target. Include the previous reconstructed endpoint in the state if quantization varies. Shared entropy coding makes estimated edge costs approximate. Re-encode the finalists, verify the full reconstruction and retain a lossless fallback. Compare a quadratic only if its extra coefficient and decode cost buy a measurable gain. Unconstrained higher-order interpolation can overshoot near peaks.

**More precision at the same size.** Keep candidates that improve size or error over their peers. At a fixed byte budget select the lowest distortion. At a fixed error limit select the smallest. For training, impose both a physical-unit peak cap and a short-window cap in addition to the existing block bound. Report failures separately. Better size and fidelity together are possible only when the old choice was inefficient.

## 6. Choose a predictor

![First and second differences of a ramp with reset to zero.](options/predict.png)

For each channel, compare raw samples, the existing first difference and a second difference. With two previous samples p and q, the linear extrapolation is 2p − q. Encode x − (2p − q) modulo the word width. Decode by accumulating twice, resetting both accumulators to zero per block. A ramp then has mostly zero residuals. Independent noise tends to grow under differencing. [RFC 9639, section 9.2.5](https://www.rfc-editor.org/rfc/rfc9639.html#section-9.2.5) gives a useful fixed-predictor reference.

**Measured size probe.** The example differences the samples once before passing them to the normal BPS1 competition. If method 2 wins, this applies two differences. Methods 0 and 1 remain possible on the differenced bytes. At 1 MiB the probe used 3,005,594 bytes versus 4,300,895, a 30.1% reduction on this smooth synthetic signal. The example verifies the inverse exactly. It does **not** time this inverse or include a new method tag. A normal reader of the probe alone would return differences, so the example keeps it in memory. Never label such a stream as an ordinary recording.

**Production choice.** Test the new transform against current methods per block, charging all metadata. Start with one choice per block. Next test channel groups when sensors differ markedly. For correlated channels try coding a reference and the simultaneous difference to it. Store the reference ID, allow no cycles and charge for decoding the reference during subset reads. Avoid long dependency chains. For packed WFDB 212, use a validated unpack/repack path that preserves padding before testing physical channel predictors. Generic three-byte words do not represent individual leads.

## 7. Store the correction

![Adding residuals to a fitted line recovers the original integer samples exactly.](options/residual.png)

This is the lossless version of adaptive curves. Let P be a deterministic integer reconstruction from sparse knots. Store R = X − P and decode X = P + R using widened arithmetic or precisely specified modular arithmetic. A training reader can skip R only when an approximate base is explicitly allowed. An archival reader must require both components and verify the original digest.

A compatible experiment can store a normal BPL1 base plus a separate BPS1 correction and a manifest binding both digests, layout and original digest. An old reader sees only the base when opening BPL1. A new reconstruction tool must join the pair. Keep the original until the pair has passed independent round trips. Count **both** sizes and verify random access to both. If the base is needed only for training, retaining BPS1 plus a disposable training cache is simpler.

For a bounded alternative, quantize residuals to multiples of 2E + 1 for integer peak allowance E. Rounding to nearest then gives at most E counts of error if the same predictor is used at both ends and arithmetic is safe. For feedback predictors, predict from already reconstructed values. Reserve missing codes, check RMS separately and reject any violation. E = 0 gives the exact path.

## 8. Pack small residuals

![Four two-bit codes fit a byte. A larger code requires a wider group or an exception.](options/packing.png)

After zigzag, try groups of 64, 128 and 256 values. Store a bit width and that many low bits per value. Width zero represents an all-zero run. For rare spikes compare widening the entire group with storing exception positions and high bits. Include group headers, padding and exceptions in the cost. Validate widths, counts, positions and total lengths before unpacking. Regular widths permit predictable loops and vectorized decoding.

Compare with partitioned Rice coding. For a nonnegative code u, parameter k costs floor(u / 2^k) + 1 + k bits. Choose k by summing that length per partition, including signaling. Bound unary runs and allow a raw escape. Rice may save bytes on sharply concentrated distributions, while variable-length reads can hurt tail latency. See [RFC 9639, residual coding](https://www.rfc-editor.org/rfc/rfc9639.html#section-9.2.7). Keep Zstandard as a baseline. A second compression layer adds work and may save little. Both proposals need new syntax.

## 9. Handle float32 separately

![XOR preserves distinct float bit patterns while rounding to a coarse grid can merge them.](options/float.png)

**Exact.** Interpret each float as an unsigned 32-bit word and XOR it with the previous word of the same channel. Reset to zero at block boundaries. Byte-shuffle and compress, or explicitly encode runs of zero XOR and significant bytes. Decode with prefix XOR. Compare actual costs with method 2, especially across sign and exponent changes. Test signed zeros, subnormals, infinities and multiple NaN payloads by bit equality. Never use floating-point subtraction for an exact inverse.

**Bounded.** BPF1 already lets callers shorten blocks. Try several power-of-two grids and compare compressed sizes with exact bytes before selecting one. The current encoder accepts the first grid passing its RMS test and then compresses that reconstruction. It can therefore sacrifice precision even if the exact block would be smaller. Add a peak check and finite-output check, exempt nonfinite channels as today and retain an exact fallback. A finer grid is inexpensive to evaluate offline. Keep the existing BPF1 representation for the selected float32 samples. An integer mantissa stream with a shared exponent would need separately defined syntax.

## 10. Select a frequency band

![At a new sample rate of 128 Hz, skipping samples aliases the 110 Hz tone to 18 Hz. Filtering first suppresses it.](options/filter.png)

Use this for a task-specific derivative. The codec has no built-in sampling rate or knowledge of which frequencies matter. A band useful for one channel can erase useful features from another. Make the selection explicit per signal group. Never apply waveform filters to labels, flags, timestamps, headers or padding.

1. Record sample rate, units, gain, channel identity, missing convention and time origin. Choose passband, transition widths, stopband attenuation and acceptable passband ripple from the model's requirements. A high-pass or notch alone does not reduce the sample count.
2. As an illustrative configuration, retain 0–40 Hz from a 512 Hz signal and target 128 Hz. Design and verify a low-pass with stopband beginning by 64 Hz, the new Nyquist frequency. Then decimate by four. This reduces raw samples by 75% before compression. Compressed savings need measurement. The plot uses [SciPy polyphase resampling](https://docs.scipy.org/doc/scipy/reference/generated/scipy.signal.resample_poly.html) with its default filter for two tones, not a validated 40 Hz design.
3. Filter continuous valid runs before slicing windows. Carry state or use overlap and crop, define padding at true boundaries, and mask unreliable edges around gaps. Correct known group delay for offline use. For causal inference, match training to the available past and avoid leakage across split boundaries.
4. Save coefficients, implementation version, phase convention, output rate, mapping from output frames to source time and exact annotations. Use independent streams for different rates. Store the finished derivative losslessly with BPS1 when evaluating filtering alone. Quantization is a separate experiment.
5. Compare against a high-precision reference on the same time grid. Measure in-band amplitude and phase error, leakage, event-time shift, edge effects and downstream validation. Also report full-band error against the original. A low in-band error cannot establish source fidelity.

For reversible multirate storage, test an integer lifting split. Predict each odd sample from adjacent evens, store its exact difference, then optionally update evens using a deterministic rounded function of neighboring differences. Undo the update before restoring odd samples. Define end extension and widened arithmetic. Both bands are required for exact recovery. A coarse lifting band has its own frequency response and must be validated before training on it alone.

## 11. Reprocess existing recordings

![BPS1 can preserve original bytes. For lossy sources, preserve reconstructed bytes and the loss history.](options/migration.png)

There are two independent promises. A newer decoder should always read historical streams. An older decoder can read new streams only when their semantics remain within its supported format. Keep the existing writer as a compatibility mode. Use a distinct magic for new predictors, irregular knots or bit packing. Unknown methods are rejected today. Silently changing method 2 would break old readers.

| Source | Safe operation | Required comparison |
|---|---|---|
| BPS1 | Verify, decode and re-encode losslessly, including opaque bytes | Original byte length and SHA-256, layout and trusted metadata |
| BPL1 or BPF1 with an original available | Generate each new derivative from the verified original | Original versus derivative under the declared metrics |
| BPL1 or BPF1 alone | Keep the original file. If needed, freeze its decoded bytes in BPS1 and record source magic, limit and digest in the manifest | Exact match to the prior reconstruction. Discarded information cannot be restored |
| Unknown container or layout | Keep opaque, or use a validated parser with a byte-exact inverse | Whole container including prefix, tail, labels, padding and missing codes |

**Migration procedure**

1. Inventory source file digest, decoded digest, format, width, channels, byte length, prefix, sample schema and provenance. Verify against an independent manifest when available. The BPS1 trailer covers decoded bytes only. In particular, a wrong layout on a verbatim block can leave its digest valid.
2. Write a new temporary object. Verify the input through its trailer before publishing any output. The streaming decoder can emit bytes before discovering corruption. Avoid pipelines that publish partial results when an upstream process fails. Existing [conversion functions](../src/convert.rs) require BPS1 input. Keep that protection against repeated quantization.
3. Reopen with an independent reader or the previous release for v1 output. Compare the entire decoded byte stream, length and digest. Exercise unaligned and cross-block windows, zero-length reads, last frames, incomplete tails where permitted, missing runs and nonfinite floats. Reject truncated payloads, stale indices and altered headers. Compare schema separately.
4. Publish the verified object and manifest atomically, rebuild the index, then switch the dataset pointer. Keep a rollback reference to the source. Never replace the sole archive with a filtered derivative or a base without its corrections.

## Reproduce and decide

From the repository root, with the normal Rust and Zstandard prerequisites:

```sh
cargo test --locked --release
cargo run --locked --release --example training
# Optional headerless, interleaved little-endian i16 input, here with 8 channels
cargo run --locked --release --example training -- /path/to/samples.i16 8
# Regenerate all illustrations, using the checked-in CSV for the timing chart
uv run --with matplotlib --with scipy python benchmarks/options.py
```

The example requires at least 1,024 complete frames and holds the input and several copies in memory. Use representative excerpts for large recordings. Its extra-difference experiment is a size probe. The random and sorted timings always use ordinary BPS1. The input and timings in this guide are synthetic. The historical collection results above are from the repository's published measurements.

**Recommended order of work**

1. Run the same request traces on existing files with sorted reads and a persistent worker. Add a verified side index if repeated opening matters. Compare 64, 256 and 1,024 KiB caps for small windows. Keep existing archives for sequential access.
2. Benchmark second differences, float XOR and packed residuals independently. Record tag frequency and include all framing, index and correction bytes. Require exact round trips and an old-reader compatibility suite before changing defaults.
3. Test adaptive BPL1 splits and better quantizer search at matched error limits before introducing irregular knots. Evaluate filtration as a separate training experiment with a retained master.
4. Use held-out recordings and subjects, including quiet runs, high-frequency channels, motion artifacts and gaps. Replay actual window lengths, strides, channel subsets, batch sizes and worker counts. Report cold open, p50/p95 batch latency, useful samples per second, decoded bytes per requested byte, peak memory, disk traffic, CPU time, GPU idle time and end-to-end epoch time. Compare against uncompressed memory-mapped data as well as today's codec.
5. For derivatives, record centered RMS and peak error per channel on actual blocks and fixed short windows, plus physical-unit errors, spectral deviation, event alignment and validation metrics over repeated seeds. Predefine tolerances per task. Keep only configurations that satisfy those requirements. Among them choose the smallest that meets the throughput target.

A result on one synthetic signal is a reason to run the next experiment. It is insufficient evidence for changing the archival default.
