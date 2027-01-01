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

The encoder considers rounding each finite channel to a power-of-two grid within a
block. It measures the squared error of the reconstructed float32 values
against the centered energy in float64 and falls back to original floats
when the bound fails. Constant channels and channels containing any
nonfinite value are copied intact. The trailer authenticates no origin.
It checks reconstructed bytes including the prefix. The current encoder additionally requires peak error at most four times the RMS allowance and compares two error budgets with exact storage. Historical streams carry no such peak guarantee.

## Optional BPX1 exact streams

BPX1 has BPS1 framing and trailer, with magic BPX1. Methods 0–2 are unchanged.
All additional methods require complete frames of width 2 or 4. Word arithmetic
wraps to the stored width. State resets to zero per block and channel. Use the
BPS1 plane order for every transform.

| Transform | Zstandard | Fixed bits | Rice |
|---|---:|---:|---:|
| BPS1 first difference | 2 | 10 | 18 |
| Second difference | 4 | 12 | 20 |
| Reference channel | 5 | 13 | 21 |
| Previous word XOR | 6 | 14 | 22 |

Second differences zigzag the signed word x[t] − 2x[t−1] + x[t−2].
Reference coding first subtracts channel zero at the same time from every
other channel, then applies the BPS1 first difference to each resulting
channel, including the unmodified reference. Undo first differences before
adding back the reference. XOR operates on bit patterns without zigzag.

Fixed bits and Rice partition the N transformed **bytes** into groups of
128 with a possibly shorter final group. Each starts on a byte boundary.
Require exactly M input bytes, N output bytes and zero final padding bits
in each group. Bit order within a byte is least significant first.

* Fixed bits store one width byte (0–8) then each value's low width bits,
  least significant first. Zero width represents a group of zeros.
* Rice stores a parameter byte k (0–8). At 8 copy the group literally.
  Otherwise encode each value v as floor(v / 2^k) zero bits, a one bit,
  then its low k bits least significant first. Reject values above 255.

Methods 7, 8, 9, 11, 15 and 16 are specified below. Other tags are invalid. BPX1 is opt-in. The strict BPS1 entry point still
rejects every other magic. Universal decoding and indexed reads accept BPX1.
Repacking is possible in either direction without interpreting the payload.

### BPX1 method 7 — spatial prediction

Only BPX1 with width 2 and complete frames may use method 7. The stream header,
block framing, 1 MiB decoded cap and trailer are unchanged. Each block resets
all predictors. The payload consists of channel models followed by one
Zstandard-compressed residual buffer.

For each channel c, in zero-based order, read one unsigned byte K followed by
K pairs of bytes. Require K ≤ min(4, c). Each pair contains an unsigned channel
index j strictly less than c and a signed two's-complement byte q. Reject
duplicate indices in a model. After the last model, decompress the remaining
payload to exactly N bytes, arranged by channel, low then high byte plane,
then time as in BPS1. Undo zigzag to obtain signed i16 residuals R.

For each channel and time, using the reconstructed signed temporal differences
D of earlier channels at that time, evaluate in signed 32-bit arithmetic:

    P = floor((32 + sum(q * D[j,t])) / 64)
    D[c,t] = wrap_i16(R[c,t] + P)
    X[c,t] = wrap_i16(X[c,t-1] + D[c,t])

The previous sample before frame zero is zero. Floor is equivalent to an
arithmetic shift right by six after adding 32. Wrap means reduce modulo 65536
and interpret as signed two's complement. The output is interleaved X in
little-endian order. All bit patterns are valid, including −32768.

The reference encoder fits up to four terms per channel using regularized
least squares with greedy selection. Only quantized q and the chosen indices
are transmitted. The decoder never fits a model. Keep the smallest of methods
0, 1 and 2 whenever method 7 including its models would tie or grow the block.
Method 7 is available only through the explicit spatial profile. Earlier
BPX1 readers that do not implement method 7 must reject the unknown tag.

### BPX1 method 8 — spatial prediction in a permuted channel order

The ordered and global profiles may write method 8. The same layout limits
as method 7 apply. Prefix the payload with exactly one byte per channel,
a permutation of 0 through channels − 1. Reject missing, out-of-range or
duplicate indices. The prefix counts toward M. The remaining bytes use
method 7 syntax in prediction order. In particular, reference indices point
to earlier positions in that order. Write reconstructed channel i to the
original interleaved channel permutation[i]. The digest still covers the
original interleaved bytes. The permutation and models reset on every block.

The tuned, search and window profiles change only the encoder. They may emit tags
0, 1, 2 and 7. Earlier method 7 readers can decode both profiles. The
ordered and global profiles can additionally emit tag 8 and need a method 8 reader.
No profile changes BPS1, BPL1 or BPF1.

### Additional BPX1 residual methods

These opt-in methods require width 2 and complete frames. All start with
the method 7 model list in original channel order. All restore the same
method 7 spatial errors R before undoing spatial prediction and temporal
differencing. No state persists across blocks. Existing BPX1 readers must
reject unknown tags. The standard spatial encoder never selects them.

| Tag | Extra header after models | Transform of R | Coder |
|---|---|---|---|
| 9 | Two signed bytes per channel | AR(2) | Zstandard |
| 11 | None | One level of reversible 5/3 lifting | Zstandard |
| 15 | None | Identity | rANS |
| 16 | Same as 9 | AR(2) | rANS |

All transforms use signed i16 inputs, widened arithmetic and modular i16
outputs. Zigzag the transformed values and split into planes as in method 7.
Zstandard outputs exactly N bytes, in the same order as method 7.

**AR(2).** For each channel c, load signed bytes a and b from the extra
header, in channel order. Starting with two zero errors, recover the original
spatial error from the decoded signed innovation V:

    R[t] = wrap_i16(V[t] + floor((a*R[t-1] + b*R[t-2] + 32)/64))

Training uses least squares on each block and quantizes coefficients in
units of 1/64. Only the integer reconstruction is normative.

**Lifting.** A single frame passes through. Otherwise the first ceil(F/2)
values of each channel are updated even samples U, followed by floor(F/2)
details H. Extend each sequence by replicating its nearest endpoint.
First recover all evens, then the odds, interleaving them in time:

    E[i] = wrap_i16(U[i] - floor((H[i-1] + H[i] + 2)/4))
    O[i] = wrap_i16(H[i] + floor((E[i] + E[i+1])/2))

**Byte rANS.** Decode two consecutive streams, first all low bytes and
then all high bytes. Each contains N/2 symbols in channel-major time order.
The first byte is the number of distinct byte values minus one. For a single
value, read one literal and repeat it for the entire stream. Otherwise read
one entry per value in strictly increasing symbol order. Entries contain a
byte symbol and a positive little-endian u16 frequency. Require the sum
to be 4096. Cumulative starts are sums of the preceding frequencies.

Read a little-endian u32 state in [2^23, 2^31). For each output symbol,
look up state modulo 4096 in the cumulative frequency intervals. For its
interval [start, start + frequency), emit the corresponding byte and set

    state = frequency * floor(state / 4096) + state % 4096 - start

While state is less than 2^23, append one input byte to its low end by
multiplying by 256 and adding the byte. Require final state 2^23 after
each stream, without consuming any extra bytes. Reject truncation,
invalid tables or states, and trailing data after the second stream.

## Optional BPI1 sidecar and batches

Little-endian header of 57 bytes, followed by zero or more 48-byte entries.

| Bytes | Field |
|---:|---|
| 4 | BPI1 |
| 8 + 8 | Compressed stream length and decoded byte length |
| 32 | Decoded SHA-256 from the verified trailer |
| 1 + 1 + 1 | Width, channels, BPX1 flag (0 or 1) |
| 2 | Loss basis points, 65535 for exact streams |
| 8 + 8 + 32 per entry | Block header file offset, decoded start, decoded block SHA-256 |

Generate after a full scan. Supply the sidecar SHA-256 from an independent
trusted manifest. Opening validates that digest, stream length, header,
trailer and offsets. Block digests are verified on access. This checks
decoded content on demand and does not attest to the compressed representation
or untouched blocks. Pin the source object version separately when required.
Use normal open for immediate whole-stream validation.

The updated windows protocol also accepts comma-separated offset/length
pairs on one line. Up to 4096 ranges and 16 MiB total per request. Output is
the concatenation in request order. Existing single-pair clients still work.

### BPX1 method 23 (opt-in spatial Rice)

Only valid for width 2 and a whole number of frames. Read the channel
permutation and spatial terms exactly as for method 8. Replace its Zstandard
frame with one byte-aligned Rice stream per channel in prediction order.
Each stream starts with the first zigzag residual as a little-endian u16
and a one-byte parameter k in 0 through 15. For each remaining frame read
k remainder bits (least significant bit first), then count zero bits up
to a terminating one to obtain the quotient q. Consume bits low to high
within each byte. The zigzag residual is (q << k) | remainder. Reject
q > (65535 >> k), a missing terminator, nonzero high padding bits at the
end of a channel, or any trailing bytes. With one frame only the three
header bytes are present. Apply the same inverse zigzag, spatial prediction,
wrapping integration and permutation as method 8.

The adaptive encoder only emits existing methods 0–2, 7 and 8. The packed
encoder can also select method 23. Both use the existing independent block
headers, size limits and decoded-byte digest. Readers must reject unknown
methods. Export with the current reader's `repack` for a BPS1-only consumer.

## Trained models and shared uploads

All integers below are little-endian. Existing BPS1 and BPX1 files are unchanged.

**BTM1** stores one model. After ASCII `BTM1` read a u8 channel count
(1–255), a u8 method (7, 8, 15, 23, 24, 25, 26 or 27), a u16 predictor prefix length
(at most ten bytes per channel plus any method 25 or 26 codebooks), then exactly that many bytes of
the corresponding BPX1 predictor prefix. Methods 8 and 23 through 27 include the
permutation. Apply all ordinary predictor validations. Only method 15
adds two tables, low bytes then high bytes, each 256 positive u16 frequencies
in symbol order summing to 4096. Append SHA-256 of all preceding model
bytes. Reject extra data in a standalone model. The digest detects
corruption and does not authenticate the source.

**BPT1** starts with ASCII `BPT1` and one complete BTM1 model, including
its digest. Follow with BPX1 block headers (u32 decoded length, u32
transport payload length, u8 method). Only method 0 with equal lengths
or the model method is legal, except that a method 27 model can also
carry method 24 blocks using the same prefix. The decoded length limit remains 1 MiB.
A method 0 payload is unchanged. For other blocks prepend the shared
predictor prefix to recover the BPX1 payload. For method 15 first replace
the transport payload as follows.

1. Read a u32 low-stream byte count, then the low stream and the remaining
   high stream. Both streams include at least four state bytes.
2. Before each stream insert its BPX1 frequency header, byte 255 then all
   256 pairs of u8 symbol and u16 frequency in increasing order.

The restored payload cannot exceed the decoded length. Update the stored
length for BPX1 output. Terminate with the same zero u32 and 32-byte
decoded waveform SHA-256 as BPX1. Reject trailing bytes. The entire BPT1
header is required to interpret compressed blocks. Use `expand-upload`
before indexing or repacking. This verifies the waveform while copying
coded streams without a new compression pass.

## Eco grouped residuals (method 24)

For BPX1 width 2 and a whole number of frames, use the method 8 permutation
and predictor prefix. After that prefix a single Zstandard frame decompresses
to exactly the decoded block length n. Let F be n / (2 × channels).
For prediction-order channel c and frame t, i = c × F + t. Combine byte i
as the low byte and byte n/2 + i as the high byte of the unsigned zigzag
residual. Use the same inverse zigzag, Q6 spatial prediction, wrapping
integration and channel restoration as method 8. BPT1 omits the prefix
per block and supplies it in the embedded method 24 BTM1 model.

Earlier readers do not know method 24. Expand BPT1 before repacking
BPX1 to BPS1 for those readers. Expansion alone preserves the method.

## Trained Huffman residuals (methods 25 and 26)

Width must be two and blocks must contain whole frames. Start with the
method 8 permutation and spatial terms. Append one codebook per channel in
prediction order. These codebooks are included in the BTM1 prefix length,
so a BPT1 file stores them just once.

A codebook starts with a u8 shift s in 0 through 11. For method 26 only,
two signed Q6 weight bytes follow. The final 16 bytes give the code lengths
of symbols 0 through 31, even symbol in the low nibble, odd in the high.
Lengths must be 1 through 8 and sum to exactly 256 slots when each length
L occupies 2^(8-L) slots. To assign codes, start at slot zero, visit symbols
by increasing length and then increasing symbol, and use the high L bits
of the current slot before advancing by its slot count.

Each channel starts on a byte boundary. Read its first spatial error as
a signed little-endian i16 literal. Read all remaining bits from low to
high within each byte. Decode the canonical code most significant code bit
first. For a symbol below 31, read s low bits least significant first and
combine them with the symbol shifted left by s. Symbol 31 escapes to a
full 16-bit least-significant-first literal whose quotient must be at least
31. Inverse zigzag the combined unsigned value.

For method 26, initialize both history values to zero after the first
literal. For every remaining value, add (q0 × previous + q1 × older + 32)
arithmetic-shifted right by six, wrapping to i16. Update history with the
reconstructed spatial error. Reject nonzero high padding bits at the end
of each channel, truncation and trailing bytes. Complete spatial inversion,
integration and electrode restoration as for method 8. There is no Zstandard
frame in either payload.

## Archive temporal prediction (method 27)

Use width 2 and complete frames. The predictor prefix is identical to
method 24. After that prefix read a u8 order K in 1 through 24. Require
at least K + 2 frames. Read K signed i8 coefficients per channel, in
prediction order, most recent lag first. The remaining bytes are one
Zstandard frame holding grouped low and high byte planes as in method 24.

Undo zigzag to obtain temporal errors E. For each channel let R[0] = E[0].
Starting at t = 1, reconstruct the spatial errors with signed i32 arithmetic.

    P[t] = (32 + sum(q[j-1] * R[t-j] for j in 1..=min(K,t-1))) >> 6
    R[t] = wrap_i16(E[t] + P[t])

The shift is arithmetic. Never use R[0] as history. Reset all history at
block boundaries. Apply method 24 spatial reconstruction, integration and
permutation to R. Order zero is represented by an ordinary method 24 block,
without an order byte. In BPT1 the shared model stores only the method 24
prefix. Every method 27 block includes its own order and coefficients.
