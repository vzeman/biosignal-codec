#![doc = include_str!("../docs/usage.md")]
pub mod convert;
mod extended;
mod index;
pub mod lossy;
mod rans;
mod rice;
mod spatial;
pub use spatial::trained;
mod spatial_search;
mod temporal;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
const BLOCK: usize = 1024 * 1024;
#[link(name = "zstd")]
extern "C" {
    fn ZSTD_compress(dst: *mut u8, cap: usize, src: *const u8, len: usize, level: i32) -> usize;
    fn ZSTD_createDCtx() -> *mut std::ffi::c_void;
    fn ZSTD_freeDCtx(ctx: *mut std::ffi::c_void) -> usize;
    fn ZSTD_decompressDCtx(
        ctx: *mut std::ffi::c_void,
        dst: *mut u8,
        cap: usize,
        src: *const u8,
        len: usize,
    ) -> usize;
    fn ZSTD_isError(code: usize) -> u32;
}
struct Decoder(*mut std::ffi::c_void);
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: this thread owns the context and frees it once.
        if !self.0.is_null() {
            unsafe {
                ZSTD_freeDCtx(self.0);
            }
        }
    }
}
thread_local! {
    // SAFETY: no parameters. Allocation failure is checked before use.
    static DECODER:Decoder=Decoder(unsafe{ZSTD_createDCtx()});
}
fn bad() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid signal stream or layout",
    )
}
fn zstd(src: &[u8], len: usize, compress: bool) -> io::Result<Vec<u8>> {
    let mut out = vec![0; len];
    // SAFETY: disjoint owned destination and borrowed input span the provided lengths.
    let n = unsafe {
        if compress {
            ZSTD_compress(out.as_mut_ptr(), len, src.as_ptr(), src.len(), 3)
        } else {
            DECODER.with(|ctx| {
                if ctx.0.is_null() {
                    return Err(io::Error::other("Zstandard context allocation failed"));
                }
                // Context never leaves its thread. This call cannot reenter Rust.
                Ok(ZSTD_decompressDCtx(
                    ctx.0,
                    out.as_mut_ptr(),
                    len,
                    src.as_ptr(),
                    src.len(),
                ))
            })?
        }
    };
    // SAFETY: pure error-code query.
    if unsafe { ZSTD_isError(n) } != 0 || n > len || (!compress && n != len) {
        return Err(bad());
    }
    out.truncate(n);
    Ok(out)
}
fn layout(width: usize, channels: usize) -> io::Result<usize> {
    if !(1..=8).contains(&width) || !(1..=255).contains(&channels) {
        return Err(bad());
    }
    Ok(width * channels)
}
// Wrap deltas at the stored word width, then separate channels and byte planes.
// A partial final frame passes through unchanged, including container padding.
fn transform(src: &[u8], w: usize, ch: usize, reverse: bool) -> Vec<u8> {
    transform_into(src, w, ch, reverse, Vec::new())
}
fn transform_into(src: &[u8], w: usize, ch: usize, reverse: bool, mut out: Vec<u8>) -> Vec<u8> {
    let stride = w * ch;
    let frames = src.len() / stride;
    out.resize(src.len(), 0);
    out[frames * stride..].copy_from_slice(&src[frames * stride..]);
    if reverse && matches!(w, 2 | 4) {
        for c in 0..ch {
            let mut prev = 0u32;
            let p = &src[c * w * frames..];
            for i in 0..frames {
                let mut v = u32::from(p[i]) | (u32::from(p[i + frames]) << 8);
                if w == 4 {
                    v |=
                        (u32::from(p[i + 2 * frames]) << 16) | (u32::from(p[i + 3 * frames]) << 24);
                }
                prev = prev.wrapping_add((v >> 1) ^ 0u32.wrapping_sub(v & 1));
                let start = i * stride + c * w;
                out[start..start + w].copy_from_slice(&prev.to_le_bytes()[..w]);
            }
        }
        return out;
    }
    let shift = 64 - 8 * w;
    for c in 0..ch {
        let mut prev = 0u64;
        for i in 0..frames {
            let start = i * stride + c * w;
            let plane = c * w * frames + i;
            let mut word = 0u64;
            for b in 0..w {
                word |= (src[if reverse {
                    plane + b * frames
                } else {
                    start + b
                }] as u64)
                    << (8 * b)
            }
            let code = if reverse {
                let diff = (word >> 1) ^ 0u64.wrapping_sub(word & 1);
                prev = prev.wrapping_add(diff);
                prev
            } else {
                let d = ((word.wrapping_sub(prev) << shift) as i64) >> shift;
                prev = word;
                ((d << 1) ^ (d >> 63)) as u64
            };
            for b in 0..w {
                out[if reverse {
                    start + b
                } else {
                    plane + b * frames
                }] = (code >> (8 * b)) as u8
            }
        }
    }
    out
}
fn best(raw: &[u8], w: usize, ch: usize) -> io::Result<(u8, Vec<u8>)> {
    let n = raw.len();
    let plain = zstd(raw, n + 65536, true)?;
    let delta = zstd(&transform(raw, w, ch, false), n + 65536, true)?;
    let (tag, data) = [(0u8, raw), (1, &plain[..]), (2, &delta[..])]
        .into_iter()
        .min_by_key(|x| x.1.len())
        .unwrap();
    Ok((tag, data.to_vec()))
}
/// Write a BPS1 stream. Width is bytes per word (1–8), channels is the
/// interleaved channel count (1–255). Use (1, 1) for unstructured bytes.
pub fn encode(input: impl Read, out: impl Write, w: usize, ch: usize) -> io::Result<()> {
    encode_blocks(input, out, w, ch, BLOCK, false)
}
/// Set a byte cap. Extended streams require a BPX1-capable reader.
pub fn encode_blocks(
    input: impl Read,
    out: impl Write,
    w: usize,
    ch: usize,
    cap: usize,
    extended: bool,
) -> io::Result<()> {
    write_blocks(input, out, w, ch, cap, Profile::from(extended), false)
}
/// Compare two half blocks against one parent, adding Rice coding in extended mode.
pub fn encode_adaptive(
    input: impl Read,
    out: impl Write,
    w: usize,
    ch: usize,
    cap: usize,
    extended: bool,
) -> io::Result<()> {
    write_blocks(input, out, w, ch, cap, Profile::from(extended), true)
}
/// Write BPX1 with up to four spatial references per interleaved little-endian
/// 16-bit channel. Falls back to exact methods 0–2 on each block.
pub fn encode_spatial(input: impl Read, out: impl Write, ch: usize, cap: usize) -> io::Result<()> {
    encode_spatial_with(input, out, ch, cap, SpatialMode::Standard)
}
/// Spatial strategies. Standard, Tuned, Search and Window require at most method 7.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpatialMode {
    Standard,
    Tuned,
    Search,
    Ordered,
    Window,
    Global,
    Joint,
    Wavelet,
    Ans,
    JointAns,
    /// Compare robust fits and a signal-dependent boundary using methods 0–2, 7, 8.
    Adaptive,
    /// Also compete a bit-packed Rice block (requires method 23).
    Packed,
    /// Reuse fixed-point predictors and encode once with method 7.
    Device,
    /// Reuse predictors and stream Rice codes (method 23), without Zstandard.
    DeviceRice,
}
/// Encode exact two-byte samples using the selected spatial strategy.
pub fn encode_spatial_with(
    input: impl Read,
    out: impl Write,
    ch: usize,
    cap: usize,
    mode: SpatialMode,
) -> io::Result<()> {
    write_blocks(input, out, 2, ch, cap, Profile::Spatial(mode), false)
}
enum Profile<'a> {
    Trained(&'a trained::Model, bool),
    Legacy,
    Extended,
    Spatial(SpatialMode),
}
impl From<bool> for Profile<'_> {
    fn from(extended: bool) -> Self {
        if extended {
            Self::Extended
        } else {
            Self::Legacy
        }
    }
}
fn write_blocks(
    mut input: impl Read,
    mut out: impl Write,
    w: usize,
    ch: usize,
    cap: usize,
    profile: Profile<'_>,
    adaptive: bool,
) -> io::Result<()> {
    let stride = layout(w, ch)?;
    if !(stride..=BLOCK).contains(&cap) {
        return Err(bad());
    }
    let mut device = spatial::device::Encoder::default();
    if let Profile::Trained(model, upload) = profile {
        device.install(model, upload);
    }
    let mut ctx = match profile {
        Profile::Spatial(SpatialMode::DeviceRice) => None,
        Profile::Trained(model, _) if !matches!(model.tag, 7 | 8 | 24 | 27) => None,
        Profile::Trained(..) | Profile::Spatial(SpatialMode::Device) => {
            let mut ctx = spatial_search::Compressor::new()?;
            // Grouped planes use an 8 KiB window except for intermediate
            // caps where the 16 KiB window won in the calibration sweep.
            let grouped =
                matches!(profile, Profile::Trained(model, _) if matches!(model.tag,24|27));
            ctx.window(
                if grouped && (cap <= 16 * 1024 || cap >= 64 * 1024) {
                    13
                } else {
                    14
                },
                8,
            )?;
            Some(ctx)
        }
        Profile::Spatial(mode) if mode != SpatialMode::Standard => {
            Some(spatial_search::Compressor::new()?)
        }
        _ => None,
    };
    let mut buf = vec![0; cap / stride * stride];
    if let Profile::Trained(model, true) = profile {
        out.write_all(b"BPT1")?;
        out.write_all(&model.to_bytes())?;
    } else {
        out.write_all(if matches!(profile, Profile::Legacy) {
            b"BPS1"
        } else {
            b"BPX1"
        })?;
        out.write_all(&[w as u8, ch as u8])?;
    }
    let mut hash = Sha256::new();
    loop {
        let mut n = 0;
        while n < buf.len() {
            match input.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if n == 0 {
            break;
        }
        let raw = &buf[..n];
        hash.update(raw);
        if matches!(
            profile,
            Profile::Trained(..) | Profile::Spatial(SpatialMode::Device | SpatialMode::DeviceRice)
        ) {
            let (tag, data) = device.encode(raw, ch, ctx.as_mut())?;

            out.write_all(&(n as u32).to_le_bytes())?;
            out.write_all(&(data.len() as u32).to_le_bytes())?;
            out.write_all(&[tag])?;
            out.write_all(data)?;
            continue;
        }
        let mut encode = |bytes: &[u8]| -> io::Result<Vec<u8>> {
            let (tag, data) = match profile {
                Profile::Trained(..) => unreachable!(),
                Profile::Spatial(mode) => spatial::choose(bytes, ch, mode, ctx.as_mut())?,
                Profile::Extended => extended::choose(bytes, w, ch, adaptive)?,
                Profile::Legacy => best(bytes, w, ch)?,
            };
            let mut block = Vec::with_capacity(data.len() + 9);
            block.extend((bytes.len() as u32).to_le_bytes());
            block.extend((data.len() as u32).to_le_bytes());
            block.push(tag);
            block.extend(data);
            Ok(block)
        };
        let parent = encode(raw)?;
        let split = if matches!(
            profile,
            Profile::Spatial(SpatialMode::Adaptive | SpatialMode::Packed)
        ) {
            spatial::boundary(raw, ch)
        } else if adaptive && n >= 4096 * stride {
            Some(n / stride / 2 * stride)
        } else {
            None
        };
        if let Some(mid) = split {
            let left = encode(&raw[..mid])?;
            let right = encode(&raw[mid..])?;
            if left.len() + right.len() < parent.len() {
                out.write_all(&left)?;
                out.write_all(&right)?;
                continue;
            }
        }
        out.write_all(&parent)?;
    }
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&hash.finalize())?;
    out.flush()
}
fn size(input: &mut impl Read) -> io::Result<usize> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b) as usize)
}
fn header(input: &mut impl Read) -> io::Result<(usize, usize)> {
    let mut header = [0; 6];
    input.read_exact(&mut header)?;
    if &header[..4] != b"BPS1" {
        return Err(bad());
    }
    let (w, ch) = (header[4] as usize, header[5] as usize);
    layout(w, ch)?;
    Ok((w, ch))
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Legacy,
    Lossy,
    Extended,
}
fn block(input: &mut impl Read, w: usize, ch: usize, kind: Kind) -> io::Result<Option<Vec<u8>>> {
    block_reuse(input, w, ch, kind, Vec::new())
}
fn block_reuse(
    mut input: &mut impl Read,
    w: usize,
    ch: usize,
    kind: Kind,
    reuse: Vec<u8>,
) -> io::Result<Option<Vec<u8>>> {
    let n = size(&mut input)?;
    if n == 0 {
        return Ok(None);
    }
    let m = size(&mut input)?;
    if (kind == Kind::Lossy && w == 2 && !n.is_multiple_of(w * ch)) || m == 0 || m > n || n > BLOCK
    {
        return Err(bad());
    }
    let mut tag = [0];
    input.read_exact(&mut tag)?;
    let mut buf = vec![0; m];
    input.read_exact(&mut buf)?;
    let raw = match tag[0] {
        0 if m == n => buf,
        1 => zstd(&buf, n, false)?,
        2 => transform_into(&zstd(&buf, n, false)?, w, ch, true, reuse),
        3 if kind == Kind::Lossy && w == 2 => lossy::restore(&buf, n, ch)?,
        7 | 8 | 9 | 11 | 15 | 16 | 23..=27 if kind == Kind::Extended && w == 2 => {
            spatial::restore(&buf, n, ch, reuse, tag[0])?
        }
        4..=6 | 10 | 12..=14 | 18 | 20..=22 if kind == Kind::Extended => {
            extended::restore(&buf, n, w, ch, tag[0])?
        }
        _ => return Err(bad()),
    };
    Ok(Some(raw))
}
fn trailer(input: &mut impl Read, hash: Sha256) -> io::Result<[u8; 32]> {
    let mut expected = [0; 32];
    input.read_exact(&mut expected)?;
    if hash.finalize()[..] != expected || input.read(&mut [0])? != 0 {
        return Err(bad());
    }
    Ok(expected)
}
type Format = ((usize, usize), Option<u16>, Kind);
fn detect(mut input: impl Read) -> io::Result<Format> {
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    let mut full = magic.as_slice().chain(input);
    match &magic {
        b"BPS1" => Ok((header(&mut full)?, None, Kind::Legacy)),
        b"BPX1" => {
            let mut h = [0; 6];
            full.read_exact(&mut h)?;
            let (w, ch) = (h[4] as usize, h[5] as usize);
            layout(w, ch)?;
            Ok(((w, ch), None, Kind::Extended))
        }
        b"BPL1" | b"BPF1" => {
            let (ch, bp) = lossy::typed_header(&mut full, &magic)?;
            Ok((
                (if &magic == b"BPL1" { 2 } else { 4 }, ch),
                Some(bp),
                Kind::Lossy,
            ))
        }
        _ => Err(bad()),
    }
}
/// Detect the format automatically. The checksum covers decoded bytes.
/// Discard all output on error.
pub fn decode(mut input: impl Read, mut out: impl Write) -> io::Result<()> {
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    if &magic == b"BPT1" {
        return trained::restore_upload(input, &mut out, false);
    }
    let mut input = magic.as_slice().chain(input);
    let ((w, ch), _, kind) = detect(&mut input)?;
    restore_stream(input, &mut out, w, ch, kind)
}
/// Require lossless BPS1.
pub fn decode_lossless(mut input: impl Read, out: impl Write) -> io::Result<()> {
    let (w, ch) = header(&mut input)?;
    restore_stream(input, out, w, ch, Kind::Legacy)
}
fn restore_stream(
    mut input: impl Read,
    mut out: impl Write,
    w: usize,
    ch: usize,
    kind: Kind,
) -> io::Result<()> {
    let mut hash = Sha256::new();
    while let Some(raw) = block(&mut input, w, ch, kind)? {
        hash.update(&raw);
        out.write_all(&raw)?;
    }
    trailer(&mut input, hash)?;
    out.flush()
}
use std::io::{Seek, SeekFrom};
struct Entry {
    offset: u64,
    start: u64,
    digest: [u8; 32],
}
/// Verified in-memory byte index with a one-block cache. Open once per recording.
pub struct Indexed<R> {
    source: R,
    entries: Vec<Entry>,
    size: u64,
    hash: [u8; 32],
    layout: (usize, usize),
    loss: Option<u16>,
    kind: Kind,
    cache: Option<(usize, Vec<u8>)>,
}
impl<R: Read + Seek> Indexed<R> {
    /// Scan and verify the whole stream once, without extracting a temporary file.
    pub fn open(source: R) -> io::Result<Self> {
        Self::scan(source, false)
    }
    /// Open an explicitly lossy BPL1 recording. The digest identifies reconstructed bytes.
    pub fn open_lossy(source: R) -> io::Result<Self> {
        Self::scan(source, true)
    }
    pub fn loss_basis_points(&self) -> Option<u16> {
        self.loss
    }
    fn scan(mut source: R, lossy: bool) -> io::Result<Self> {
        source.rewind()?;
        let (layout, loss, kind) = detect(&mut source)?;
        if lossy && (loss.is_none() || layout.0 != 2) {
            return Err(bad());
        }

        let mut hash = Sha256::new();
        let mut entries = Vec::new();
        let mut size = 0u64;
        loop {
            let offset = source.stream_position()?;
            let Some(data) = block(&mut source, layout.0, layout.1, kind)? else {
                break;
            };
            entries.push(Entry {
                offset,
                start: size,
                digest: Sha256::digest(&data).into(),
            });
            size = size.checked_add(data.len() as u64).ok_or_else(bad)?;
            hash.update(data);
        }
        let hash = trailer(&mut source, hash)?;
        Ok(Self {
            source,
            entries,
            size,
            hash,
            layout,
            loss,
            kind,
            cache: None,
        })
    }
    /// SHA-256 of decoded bytes. Only lossless streams reproduce the original.
    pub fn sha256(&self) -> [u8; 32] {
        self.hash
    }
    pub fn byte_len(&self) -> u64 {
        self.size
    }
    /// Read exactly buf.len() bytes from the decoded signal at a byte offset.
    pub fn read_at(&mut self, mut pos: u64, mut buf: &mut [u8]) -> io::Result<()> {
        if pos > self.size || buf.len() as u64 > self.size - pos {
            return Err(bad());
        }
        while !buf.is_empty() {
            let i = self.entries.partition_point(|entry| entry.start <= pos) - 1;
            let entry = &self.entries[i];
            if self.cache.as_ref().map(|x| x.0) != Some(i) {
                self.source.seek(SeekFrom::Start(entry.offset))?;
                let reuse = self.cache.take().map(|(_, data)| data).unwrap_or_default();
                let data = block_reuse(
                    &mut self.source,
                    self.layout.0,
                    self.layout.1,
                    self.kind,
                    reuse,
                )?
                .ok_or_else(bad)?;
                if Sha256::digest(&data)[..] != entry.digest {
                    return Err(bad());
                }
                self.cache = Some((i, data))
            }
            let start = (pos - entry.start) as usize;
            let chunk = &self.cache.as_ref().unwrap().1[start..];
            let take = buf.len().min(chunk.len());
            buf[..take].copy_from_slice(&chunk[..take]);
            buf = &mut buf[take..];
            pos += take as u64;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        for w in 1..=8 {
            for ch in [1, 2, 20, 255] {
                let mut x = 1u64;
                let data: Vec<_> = (0..10003)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        x as u8
                    })
                    .collect();
                assert_eq!(
                    transform(&transform(&data, w, ch, false), w, ch, true),
                    data
                );
                let mut packed = vec![];
                encode(&data[..], &mut packed, w, ch).unwrap();
                let mut decoded = vec![];
                decode(&packed[..], &mut decoded).unwrap();
                assert_eq!(data, decoded);
            }
        }
    }
    #[test]
    fn integrity() {
        for data in [
            vec![],
            vec![3; 1],
            vec![0; BLOCK + 3],
            (0..300000i32).flat_map(i32::to_le_bytes).collect(),
        ] {
            let mut b = vec![];
            encode(&data[..], &mut b, 4, 3).unwrap();
            let mut out = vec![];
            decode(&b[..], &mut out).unwrap();
            assert_eq!(data, out);
            for i in [0, 4, b.len() - 1] {
                let mut v = b.clone();
                v[i] ^= 255;
                assert!(decode(&v[..], io::sink()).is_err())
            }
            assert!(decode(&b[..b.len() - 1], io::sink()).is_err());
            b.push(0);
            assert!(decode(&b[..], io::sink()).is_err());
        }
    }
}
