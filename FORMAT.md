# BPS1 wire format

All multi-byte integers in framing are unsigned little-endian. A stream represents exactly one original byte sequence.

| Field | Bytes | Meaning |
|---|---:|---|
| Magic | 4 | ASCII BPS1 |
| Width | 1 | 1–8 bytes per sample word |
| Channels | 1 | 1–255 interleaved words per frame |
| Block length N | 4 | Original bytes, at most 1,048,576. Zero ends the block list. |
| Stored length M | 4 | 1 through N |
| Method | 1 | 0 verbatim, 1 Zstandard, 2 predicted bytes followed by Zstandard |
| Payload | M | Repeat from block length after payload |
| Trailer | 32 | Raw SHA-256 of concatenated original bytes immediately after the zero length |

Method 0 requires M = N. Both Zstandard methods must decode to exactly N bytes. Reject unknown methods, out-of-range fields, truncation, digest mismatch and trailing bytes. The digest covers original data only. Enforce application-specific limits on total input, output and index size when processing untrusted files.

## Predictor

Within each block, process complete frames only. For each channel reset the previous word to zero. Interpret a word as little-endian and subtract its predecessor modulo 2^(8 × width). Interpret that difference as signed two's complement. Encode nonnegative differences as twice their value and negative differences as twice the absolute value minus one. Store bytes ordered by channel, then byte position from least significant to most significant, then time. Copy any incomplete final frame unchanged at the end. Decoding reverses the permutation and zigzag mapping and performs modular addition. No prediction state crosses blocks.

The reference encoder rounds block capacity down to a whole number of frames. It chooses the shortest of verbatim, direct Zstandard and transformed Zstandard per block, favoring earlier methods in a tie.

## Persistent reader

Run `biosignal-codec windows FILE`. After a successful verification the process writes one ASCII line with original byte count, a space, lowercase SHA-256 hex and newline. Send a decimal byte offset, space, decimal length and newline on standard input. Read exactly that many binary bytes on standard output before sending another request. A request can span blocks and is limited to 16 MiB. Close stdin when finished. An invalid request terminates the process with a nonzero exit. Never mix diagnostic output from stderr into stdout.

## Optional BPL1 waveform format

BPL1 accepts complete interleaved frames of signed little-endian i16 samples.
The universal decoder detects this magic. Strict BPS1 readers reject it.

* The first seven bytes are ASCII BPL1, one channel count (1–255), and a
  little-endian u16 loss limit in basis points (0–10000). Follow with
  the raw 32-byte SHA-256 of those seven bytes.
* Use the BPS1 block framing and limits with implicit width 2. N must be
  divisible by twice the channel count. Methods 0–2 are exact. Method 3
  stores one substream per channel in order, consuming M bytes exactly.
* Each substream starts with knot spacing S (u16, 1–256), quantizer step Q
  (u16, 1–65535), and compressed length (u32). Decode this many bytes as
  Zstandard, reversing the BPS1 predictor with width 2 and one channel.
  For F frames require exactly 2 × (1 + ceil((F−1)/S)) decoded bytes.
* Interpret each knot as signed i16. Its location is min(index × S, F−1).
  Multiply values by Q, interpolate linearly between consecutive locations
  using their actual distance, round nearest with ties away from zero,
  and saturate to [−32767,32767]. At S=1 the code −32768 passes through
  unchanged. Reinterleave channels in the original order.
* A zero N and SHA-256 of all reconstructed bytes end the stream.
  Reject trailing bytes. These checksums do not authenticate a sender.
  The error bound is checked at encoding and requires the original signal
  for independent verification.

The encoder divides input into the largest whole frames fitting 1 MiB.
For each channel and block exclude missing values (−32768), preserving
their positions and disabling splines when any are present. For n valid
samples define E = n × sum(x²) − sum(x)². With basis-point limit b and
sample errors d, the encoder checks both inequalities with integer arithmetic.

    n × sum(d²) × 10000² ≤ E × b²
    n² × max(d²) × 10000² ≤ 16 × E × b²

Zero variance permits only exact reconstruction. An empty set of valid
samples is preserved. The encoder tries quantization and linear splines
at a selection of spacings and steps, keeping the smallest tested payload
within bounds. As a fallback the original block is coded by methods 0–2.
The BPL1 header adds 33 bytes compared with BPS1. Per-channel selection
can change when benchmarking extracted channels because frame size sets
block boundaries.

The CLI uses percentage units for `pack-lossy-i16 CHANNELS LOSS_PERCENT`
and `quantize-i16 CHANNELS LOSS_PERCENT` (without splines).
`unpack-lossy` decodes BPL1. `windows-lossy FILE` follows the persistent
reader protocol with the reconstructed byte count and digest.

## BPF1 float32 conversion

The BPL1 header layout uses magic BPF1 instead, with SHA-256 over the
first seven bytes including the magic. Blocks and trailer follow BPS1 with
width 4 and the declared channel count. Only modes 0–2 are supported.
An optional verbatim first block carries an exact application prefix of
up to 1 MiB. Decoding simply concatenates decoded blocks, including the
prefix. No container interpretation is needed to decode.

The encoder rounds each finite channel to a power-of-two grid within a
block. It measures the squared error of the reconstructed float32 values
against the centered energy in float64 and falls back to original floats
when the bound fails. Constant channels and channels containing any
nonfinite value are copied intact. The trailer authenticates no origin.
It checks reconstructed bytes including the prefix.
