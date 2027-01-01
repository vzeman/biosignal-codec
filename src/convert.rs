//! Conversion of verified, headerless little-endian samples. The caller must
//! specify the sample type because BPS1 only records the width and channels.
use super::{bad, best, block, header, layout, lossy, trailer, BLOCK};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read, Write};

struct Blocks<R> {
    source: R,
    data: Cursor<Vec<u8>>,
    w: usize,
    ch: usize,
    kind: super::Kind,
    hash: Option<Sha256>,
}
impl<R: Read> Read for Blocks<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.data.position() as usize == self.data.get_ref().len() {
            let Some(hash) = &mut self.hash else {
                return Ok(0);
            };
            if let Some(data) = block(&mut self.source, self.w, self.ch, self.kind)? {
                hash.update(&data);
                self.data = Cursor::new(data);
            } else {
                trailer(&mut self.source, self.hash.take().unwrap())?;
                return Ok(0);
            }
        }
        self.data.read(buf)
    }
}
fn source<R: Read>(mut source: R, width: usize) -> io::Result<Blocks<R>> {
    let (w, ch) = header(&mut source)?;
    if w != width {
        return Err(bad());
    }
    Ok(Blocks {
        source,
        data: Cursor::default(),
        w,
        ch,
        kind: super::Kind::Legacy,
        hash: Some(Sha256::new()),
    })
}
/// Convert a BPS1 stream of interleaved i16 samples to BPL1. Discard output on error.
pub fn i16(input: impl Read, out: impl Write, limit: u16) -> io::Result<()> {
    let src = source(input, 2)?;
    let ch = src.ch;
    lossy::encode(src, out, ch, limit)
}

fn quantize(raw: &mut [u8], ch: usize, limit: u16) {
    for c in 0..ch {
        let x: Vec<_> = raw
            .chunks_exact(4 * ch)
            .map(|p| f32::from_le_bytes(p[c * 4..c * 4 + 4].try_into().unwrap()) as f64)
            .collect();
        if x.iter().any(|a| !a.is_finite()) {
            continue;
        }
        let n = x.len() as f64;
        let mean = x.iter().sum::<f64>() / n;
        let energy = x.iter().map(|a| (a - mean).powi(2)).sum::<f64>();
        let budget = energy * (limit as f64 / 10000.).powi(2);
        if budget == 0. || x.iter().all(|v| *v == x[0]) {
            continue;
        }
        let mut step = 2f64.powf(((budget / n).sqrt() * 3.4).log2().floor());
        for _ in 0..3 {
            let y: Vec<_> = x
                .iter()
                .map(|a| ((a / step).round() * step) as f32)
                .collect();
            let err = x
                .iter()
                .zip(&y)
                .map(|(a, b)| (a - f64::from(*b)).powi(2))
                .sum::<f64>();
            if err <= budget * 0.999999
                && x.iter()
                    .zip(&y)
                    .all(|(a, b)| b.is_finite() && (a - f64::from(*b)).powi(2) * n <= 16. * budget)
            {
                for (p, v) in raw.chunks_exact_mut(4 * ch).zip(y) {
                    p[c * 4..c * 4 + 4].copy_from_slice(&v.to_le_bytes())
                }
                break;
            }
            step *= 0.5;
        }
    }
}
/// Convert BPS1 float32 signals. Use frames to set the maximum block length.
/// Nonfinite channels are copied intact within that block. Discard output on error.
pub fn f32(input: impl Read, out: impl Write, limit: u16, frames: usize) -> io::Result<()> {
    let src = source(input, 4)?;
    let ch = src.ch;
    floats(src, out, limit, frames, ch, 0)
}
/// For validated containers with an exact prefix followed only by f32 frames.
/// The source BPS1 must have 4-byte words, even for an opaque prefix.
pub fn f32_payload(
    input: impl Read,
    out: impl Write,
    limit: u16,
    frames: usize,
    ch: usize,
    prefix: usize,
) -> io::Result<()> {
    if prefix == 0 || prefix > BLOCK {
        return Err(bad());
    }
    floats(source(input, 4)?, out, limit, frames, ch, prefix)
}
fn floats(
    mut src: impl Read,
    mut out: impl Write,
    limit: u16,
    frames: usize,
    ch: usize,
    prefix: usize,
) -> io::Result<()> {
    let stride = layout(4, ch)?;
    if frames == 0 || frames > BLOCK / stride || limit > 10000 {
        return Err(bad());
    }
    let mut h = b"BPF1".to_vec();
    h.push(ch as u8);
    h.extend(limit.to_le_bytes());
    out.write_all(&h)?;
    out.write_all(&Sha256::digest(h))?;
    let mut hash = Sha256::new();
    if prefix > 0 {
        let mut bytes = vec![0; prefix];
        src.read_exact(&mut bytes)?;
        hash.update(&bytes);
        out.write_all(&(prefix as u32).to_le_bytes())?;
        out.write_all(&(prefix as u32).to_le_bytes())?;
        out.write_all(&[0])?;
        out.write_all(&bytes)?;
    }
    let mut raw = Vec::with_capacity(frames * stride);
    loop {
        raw.clear();
        src.by_ref()
            .take((frames * stride) as u64)
            .read_to_end(&mut raw)?;
        if raw.is_empty() {
            break;
        }
        if !raw.len().is_multiple_of(stride) {
            return Err(bad());
        }
        let (mut tag, mut data) = best(&raw, 4, ch)?;
        if limit > 0 {
            let original = raw.clone();
            for bp in [limit, limit / 2] {
                if bp == 0 {
                    continue;
                }
                let mut trial = original.clone();
                quantize(&mut trial, ch, bp);
                let candidate = best(&trial, 4, ch)?;
                if candidate.1.len() < data.len() {
                    (tag, data) = candidate;
                    raw = trial;
                }
            }
        }
        hash.update(&raw);
        out.write_all(&(raw.len() as u32).to_le_bytes())?;
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(&[tag])?;
        out.write_all(&data)?;
    }
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&hash.finalize())?;
    out.flush()
}

/// Reblock verified exact streams without interpreting sample types.
/// Publish output only on success. Lossy inputs are deliberately rejected.
pub fn repack(source: impl Read, out: impl Write, cap: usize, extended: bool) -> io::Result<()> {
    let blocks = exact_blocks(source)?;
    let (w, ch) = (blocks.w, blocks.ch);
    super::encode_blocks(blocks, out, w, ch, cap, extended)
}
/// Repack verified two-byte BPS1 or BPX1 data. Discard output on error.
pub fn repack_spatial(source: impl Read, out: impl Write, cap: usize) -> io::Result<()> {
    repack_spatial_with(source, out, cap, super::SpatialMode::Standard)
}
/// Repack an exact two-byte stream with a specified spatial mode.
pub fn repack_spatial_with(
    source: impl Read,
    out: impl Write,
    cap: usize,
    mode: super::SpatialMode,
) -> io::Result<()> {
    let blocks = exact_blocks(source)?;
    if blocks.w != 2 {
        return Err(bad());
    }
    let ch = blocks.ch;
    super::encode_spatial_with(blocks, out, ch, cap, mode)
}
/// Stream a verified BPS1/BPX1 recording into a new trained upload.
/// Discard all output on error, including a late digest mismatch.
pub fn repack_upload(
    source: impl Read,
    out: impl Write,
    cap: usize,
    model: &crate::trained::Model,
) -> io::Result<()> {
    let blocks = exact_blocks(source)?;
    if blocks.w != 2 || blocks.ch != model.channels() {
        return Err(bad());
    }
    model.encode(blocks, out, cap, true)
}
fn exact_blocks<R: Read>(mut source: R) -> io::Result<Blocks<R>> {
    let ((w, ch), loss, kind) = super::detect(&mut source)?;
    if loss.is_some() {
        return Err(bad());
    }
    Ok(Blocks {
        source,
        data: Cursor::default(),
        w,
        ch,
        kind,
        hash: Some(Sha256::new()),
    })
}
