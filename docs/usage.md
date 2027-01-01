# Rust library and command reference

Use stable Rust and the system Zstandard library (`libzstd-dev` on Debian or Ubuntu,
`brew install zstd` on macOS). For a nonstandard installation, set `ZSTD_LIB_DIR`
to the directory containing the library. Run `cargo install --locked --path .`
in the checkout for the CLI or add this dependency in a consuming project.

```toml
[dependencies]
biosignal-codec = { git = "https://github.com/vzeman/biosignal-codec", branch = "main" }
```

Commit the consuming application's Cargo.lock to pin the resolved revision.
Use `cargo doc --no-deps --open` in the codec checkout for API signatures.
The optional Cargo feature `portable` forces portable reconstruction for testing
on Arm. Both paths use the same file formats. The library uses std and libzstd.
Measure RAM and energy on the target hardware before deploying to a recorder.

## First recording

Keep sample rate, units, electrode names, order, timestamps and calibration
alongside the file. Arrange frames in time order with all channels adjacent
within each frame. For two i16 channels the first four bytes are left and
right at time zero. Use little-endian samples. The codec consumes bytes and
does not parse EDF or rescale digital readings.

```rust
use biosignal_codec::{decode, encode, Indexed};
use std::io::Cursor;

fn main() -> std::io::Result<()> {
    let raw: Vec<u8> = [10i16, -8, 11, -9, 13, -7]
        .into_iter().flat_map(i16::to_le_bytes).collect();
    let mut file = Vec::new();
    encode(&raw[..], &mut file, 2, 2)?;
    let mut restored = Vec::new();
    decode(&file[..], &mut restored)?;
    assert_eq!(restored, raw);

    let mut reader = Indexed::open(Cursor::new(&file))?;
    let mut frame = [0; 4];
    reader.read_at(4, &mut frame)?;
    assert_eq!(frame, raw[4..8]);
    Ok(())
}
```

```sh
biosignal-codec pack 2 64 < session.i16 > session.bps
biosignal-codec unpack < session.bps > restored.i16
cmp session.i16 restored.i16
```

Use buffered files in place of slices and vectors for large recordings.
Streaming operations can write bytes before validating the trailer. Write to a
fresh temporary path, check the result and publish only after success. Preserve
the source until verification completes. Commands below omit the common
`biosignal-codec` prefix. Data flows from stdin to stdout unless a file is named.

## Lossless encoding

`W` is bytes per sample (1–8), `C` is channel count (1–255), and `B` is
uncompressed bytes per block, from one frame through 1,048,576 bytes.
The encoder rounds the cap down to whole frames. Start with 65,536 for
random access or 1,048,576 for bulk storage. Smaller blocks reduce the
work per isolated read and increase framing overhead.

| CLI | Rust call after input and output | Use |
|---|---|---|
| `pack W C` | `encode(…, W, C)` | Standard BPS1 with a 1 MiB cap |
| `pack-blocks W C B` | `encode_blocks(…, W, C, B, false)` | BPS1 with a custom cap |
| `pack-extended W C B` | `encode_blocks(…, W, C, B, true)` | BPX1 with additional predictors and Rice coding |
| `pack-split W C B` | `encode_adaptive(…, W, C, B, false)` | Compare whole and split BPS1 blocks |
| `pack-dense W C B` | `encode_adaptive(…, W, C, B, true)` | Split search with BPX1 candidates |
| `pack-spatial C B [MODE]` | `encode_spatial(…, C, B)` or `encode_spatial_with(…, C, B, mode)` | BPX1 for correlated two-byte channels |

### Spatial mode choices

Pass one CLI spelling or the corresponding Rust `SpatialMode` variant.
These encoders fit the current recording. No external model is needed.

| CLI | Rust | Selection |
|---|---|---|
| omit | Standard | Predict channels from earlier channels in acquisition order |
| `device` | Device | Reuse integer predictors and compress once |
| `device-rice` | DeviceRice | Use Rice codes instead of Zstandard for residuals |
| `tuned` | Tuned | Compare additional fits in the original order |
| `search` | Search | Refine predictor weights and test dropping references |
| `ordered` | Ordered | Try a correlation-based electrode order |
| `window` | Window | Search Zstandard parameters for tuned residuals |
| `global` | Global | Compare several complete channel orders and tune compression |
| `adaptive` | Adaptive | Try robust fits and a signal-dependent split |
| `packed` | Packed | Add bit-packed Rice to adaptive selection |
| `joint` | Joint | Predict spatial errors from two previous errors |
| `wavelet` | Wavelet | Apply reversible integer wavelet lifting |
| `ans` | Ans | Fit per-block entropy tables for residual bytes |
| `joint-ans` | JointAns | Compare temporal prediction and entropy coding together and separately |

## Calibrated recording and archiving

Use a prior segment with the same channel layout, at least two complete frames
and at most 16 MiB. Keep calibration separate from evaluation recordings.
Use the same block cap for calibration and recording when tuning Eco or Archive.

```rust
use biosignal_codec::{decode, trained::{self, Model}};
use std::io::Result;

fn main() -> Result<()> {
    let calibration: Vec<u8> = (0..4096i16).flat_map(i16::to_le_bytes).collect();
    let raw: Vec<u8> = (0..2048i16).rev().flat_map(i16::to_le_bytes).collect();
    let saved = Model::train_eco(&calibration, 2, 32768)?.to_bytes();
    let model = Model::from_bytes(&saved)?;
    assert_eq!(model.channels(), 2);
    let mut upload = Vec::new();
    model.encode(&raw[..], &mut upload, 32768, true)?;
    let mut indexed_file = Vec::new();
    trained::expand(&upload[..], &mut indexed_file)?;
    let mut restored = Vec::new();
    decode(&indexed_file[..], &mut restored)?;
    assert_eq!(restored, raw);
    Ok(())
}
```

```sh
biosignal-codec train-spatial 64 eco 32768 < baseline.i16 > recorder.btm
biosignal-codec pack-upload 64 32768 recorder.btm < session.i16 > upload.bpt
biosignal-codec expand-upload < upload.bpt > training.bpx
biosignal-codec train-spatial 64 archive 1048576 < baseline.i16 > archive.btm
biosignal-codec repack-upload 1048576 archive.btm < training.bpx > archive.bpt
biosignal-codec unpack < archive.bpt > restored.i16
cmp session.i16 restored.i16
```

`train-spatial C MODE [B]` writes BTM1. In Rust call
`trained::Model::train(raw, C, mode)` with a `trained::Mode` variant.
Only Eco and Archive accept a custom calibration cap through
`Model::train_eco(raw, C, B)` and `Model::train_archive(raw, C, B)`.
Use `eco_model.into_archive()?` to reuse an Eco fit.

| CLI | Rust | Model |
|---|---|---|
| `natural` | Natural | Fixed spatial weights in input order |
| `ordered` | Ordered | Fixed weights with a learned permutation |
| `rice` | Rice | Ordered prediction with block-specific Rice parameters |
| `ans` | Ans | Natural order with trained residual byte frequencies |
| `table` | Table | Channel-specific Huffman codes |
| `table-ar` | TableAr | Huffman codes and second-order temporal prediction |
| `eco` | Eco | Grouped residual bytes and offline order selection, default 64 KiB |
| `archive` | Archive | Eco plus temporal search through order 24, default 1 MiB |

`pack-trained C B MODEL` calls `model.encode(input, output, B, false)` for
indexable BPX1. `pack-upload C B MODEL` passes `true` for BPT1, which embeds
one model per stream. Both decode without the BTM1 file. Use
`expand-upload` (`trained::expand`) before indexing or repacking BPT1.

## Reprocess losslessly

These commands read BPS1 or BPX1 and obtain the layout from the stream.
Keep the original electrode order in any replacement calibration.

| CLI | Rust call after input and output | Destination |
|---|---|---|
| `repack B` | `convert::repack(…, B, false)` | BPS1 for older readers |
| `repack-extended B` | `convert::repack(…, B, true)` | BPX1 |
| `repack-spatial B [MODE]` | `convert::repack_spatial(…, B)` or `convert::repack_spatial_with(…, B, mode)` | Two-byte input to spatial BPX1 |
| `repack-upload B MODEL` | `convert::repack_upload(…, B, &model)` | Two-byte input to BPT1 |

New readers accept original streams. Older readers need support for every
method used in a file. For a legacy client, expand BPT1 and run `repack 65536`.
Rebuild any sidecar when the encoded bytes change.

## Optional bounded loss

`P` is a CLI percentage from 0 to 100 with up to two decimal places.
Rust accepts integer basis points, so `0.50` on the CLI is `50` in Rust.
The limit applies to per-channel RMS error relative to centered signal RMS
within a block. Validate downstream features separately. Preserve lossless
originals for future analysis. Filtering also removes information and is
outside the lossless profiles.

| CLI | Rust call after input and output | Input and operation |
|---|---|---|
| `pack-lossy-i16 C P` | `lossy::encode(…, C, limit)` | Raw i16 to BPL1 with spline candidates |
| `quantize-i16 C P` | `lossy::encode_with_splines(…, C, limit, false)` | Raw i16 with splines disabled |
| `pack-adaptive C P B` | `lossy::adaptive(…, C, limit, B)` | Raw i16 with extra quantizers and split search |
| `convert-i16 P` | `convert::i16(…, limit)` | Two-byte BPS1 to BPL1 |
| `convert-f32 P F` | `convert::f32(…, limit, F)` | Four-byte BPS1 to BPF1 in groups of F frames |
| `convert-f32-payload P F C N` | `convert::f32_payload(…, limit, F, C, N)` | Preserve N prefix bytes before known float32 frames |

## Decode, verify and read training windows

* `unpack` calls `decode` for BPS1, BPX1, BPT1, BPL1 or BPF1.
  `unpack-lossless` calls `decode_lossless` for strict BPS1.
  `unpack-lossy` calls `lossy::decode` for strict BPL1.
* `windows FILE` uses `Indexed::open` to verify an entire seekable recording.
  `windows-lossy FILE` uses `Indexed::open_lossy` for BPL1.
  Inspect `byte_len()`, `sha256()` and `loss_basis_points()` before training.
  For lossy data the digest identifies reconstructed bytes.
* `index FILE > recording.bpi` saves `sidecar()?`. Pin the SHA-256 of the
  **sidecar** in a trusted manifest. Supply that hex digest to
  `windows FILE recording.bpi SHA256` or its 32 bytes to
  `Indexed::open_indexed(source, &sidecar, expected)`. This verifies blocks
  on demand. Untouched blocks remain unchecked.
* The windows process prints decoded byte length and waveform SHA-256 on
  one line. Send `offset length` pairs separated by commas, one batch per
  line. Read exactly the sum of the requested lengths as binary bytes in
  request order. Limits are 4,096 ranges and 16 MiB per line.
  In Rust use `read_at(offset, &mut buffer)` or `read_many_into(&mut requests)`
  with pairs of byte offsets and mutable slices. Multiply frame indices by
  `W * C` for byte offsets. Keep a reader open per worker across batches.
