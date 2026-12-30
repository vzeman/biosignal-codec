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
