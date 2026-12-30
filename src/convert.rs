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
            if let Some(data) = block(&mut self.source, self.w, self.ch, false)? {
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
            if err <= budget * 0.999999 {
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
        if limit > 0 {
            quantize(&mut raw, ch, limit)
        }
        let (tag, data) = best(&raw, 4, ch)?;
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
