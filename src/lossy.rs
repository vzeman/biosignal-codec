//! Optional BPL1 compression for interleaved little-endian i16 signal samples.
use super::{bad, best, block, layout, size, trailer, transform, zstd, BLOCK};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub(crate) fn header(input: &mut impl Read) -> io::Result<(usize, u16)> {
    typed_header(input, b"BPL1")
}
pub(crate) fn typed_header(input: &mut impl Read, magic: &[u8; 4]) -> io::Result<(usize, u16)> {
    let mut h = [0; 7];
    let mut digest = [0; 32];
    input.read_exact(&mut h)?;
    input.read_exact(&mut digest)?;
    let limit = u16::from_le_bytes([h[5], h[6]]);
    if &h[..4] != magic || h[4] == 0 || limit > 10000 || Sha256::digest(h)[..] != digest {
        return Err(bad());
    }
    Ok((h[4] as usize, limit))
}

fn interpolate(knots: &[i16], spacing: usize, step: i64, n: usize) -> Vec<i16> {
    if spacing == 1 {
        return knots
            .iter()
            .map(|&v| {
                if v == i16::MIN {
                    v
                } else {
                    (i64::from(v) * step).clamp(-32767, 32767) as i16
                }
            })
            .collect();
    }
    let mut out = Vec::with_capacity(n);
    for pair in knots.windows(2) {
        let len = spacing.min(n - 1 - out.len()) as i64;
        for i in 0..len {
            let num = (i64::from(pair[0]) * (len - i) + i64::from(pair[1]) * i) * step;
            out.push(((num + num.signum() * (len / 2)) / len).clamp(-32767, 32767) as i16);
        }
    }
    out.push((i64::from(*knots.last().unwrap()) * step).clamp(-32767, 32767) as i16);
    out
}

fn channel(x: &[i16], limit: u16, splines: bool, search: bool) -> io::Result<Vec<u8>> {
    // Exclude the WFDB missing code from variance and preserve its locations.
    let mut n = 0i128;
    let mut sum = 0i128;
    let mut squares = 0i128;
    for &v in x {
        if v != i16::MIN {
            n += 1;
            sum += i128::from(v);
            squares += i128::from(v).pow(2);
        }
    }
    let missing = n != x.len() as i128;
    n = n.max(1);
    let energy = n * squares - sum * sum;
    let budget = energy * i128::from(limit).pow(2);
    let allowed = budget / (100_000_000 * n);
    let rms = (budget as f64).sqrt() / (10000. * n as f64);
    let mut winner = Vec::new();
    let mut steps = vec![1];
    if allowed > 0 {
        for factor in [2., 3.4] {
            steps.push((rms * factor).clamp(1., 65535.) as u16);
        }
        if search {
            let last = *steps.last().unwrap();
            steps.extend([last.saturating_sub(1).max(1), last.saturating_add(1)]);
            steps.sort_unstable();
        }
        steps.dedup();
    }
    for spacing in [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 64, 128, 256] {
        if spacing > 1 && (spacing >= x.len() || (allowed == 0 && !search) || missing || !splines) {
            break;
        }
        for &step in &steps {
            let q = i64::from(step);
            let mut knots: Vec<_> = x.iter().step_by(spacing).copied().collect();
            if !(x.len() - 1).is_multiple_of(spacing) {
                knots.push(x[x.len() - 1])
            }
            if step > 1 {
                for k in &mut knots {
                    if *k == i16::MIN {
                        continue;
                    }
                    let v = i64::from(*k);
                    *k = ((v + v.signum() * (q / 2)) / q) as i16;
                }
            }
            if spacing != 1 || step != 1 {
                let decoded = interpolate(&knots, spacing, q, x.len());
                let mut error = 0i128;
                let mut peak = 0;
                for (&a, b) in x.iter().zip(decoded) {
                    let d = (i128::from(a) - i128::from(b)).pow(2);
                    peak = peak.max(d);
                    error += d;
                    if error > allowed {
                        break;
                    }
                }
                if error > allowed || peak * n * n * 100_000_000 > 16 * budget {
                    continue;
                }
            }
            let bytes: Vec<_> = knots.iter().flat_map(|k| k.to_le_bytes()).collect();
            let compressed = zstd(&transform(&bytes, 2, 1, false), bytes.len() + 65536, true)?;
            if winner.is_empty() || compressed.len() + 8 < winner.len() {
                winner.clear();
                winner.extend((spacing as u16).to_le_bytes());
                winner.extend(step.to_le_bytes());
                winner.extend((compressed.len() as u32).to_le_bytes());
                winner.extend(compressed);
            }
        }
        // Avoid larger strides on signals that cannot tolerate the first decimation.
        if !search && spacing == 2 && winner[..2] == [1, 0] {
            break;
        }
    }
    Ok(winner)
}

pub(crate) fn restore(mut src: &[u8], n: usize, ch: usize) -> io::Result<Vec<u8>> {
    let frames = n / (2 * ch);
    let mut out = vec![0; n];
    for c in 0..ch {
        let mut h = [0; 4];
        src.read_exact(&mut h)?;
        let spacing = u16::from_le_bytes([h[0], h[1]]) as usize;
        let step = u16::from_le_bytes([h[2], h[3]]);
        let m = size(&mut src)?;
        if !(1..=256).contains(&spacing) || step == 0 || m > src.len() {
            return Err(bad());
        }
        let count = (frames - 1).div_ceil(spacing) + 1;
        let raw = transform(&zstd(&src[..m], 2 * count, false)?, 2, 1, true);
        src = &src[m..];
        let knots: Vec<_> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect();
        let data = if spacing == 1 && step == 1 {
            knots
        } else {
            interpolate(&knots, spacing, i64::from(step), frames)
        };
        for (frame, v) in out.chunks_exact_mut(2 * ch).zip(data) {
            frame[2 * c..2 * c + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
    if !src.is_empty() {
        return Err(bad());
    }
    Ok(out)
}

/// Encode complete i16 frames. 100 basis points means at most 1% centered
/// RMS error per channel per block. Zero preserves all samples.
pub fn encode(input: impl Read, out: impl Write, ch: usize, limit: u16) -> io::Result<()> {
    encode_with_splines(input, out, ch, limit, true)
}

/// Set splines to false to restrict the search to sample quantization and lossless blocks.
pub fn encode_with_splines(
    input: impl Read,
    out: impl Write,
    ch: usize,
    limit: u16,
    splines: bool,
) -> io::Result<()> {
    write_stream(input, out, ch, limit, splines, BLOCK, false)
}
/// Search more quantizers and compare a block against two independent halves.
pub fn adaptive(
    input: impl Read,
    out: impl Write,
    ch: usize,
    limit: u16,
    cap: usize,
) -> io::Result<()> {
    write_stream(input, out, ch, limit, true, cap, true)
}
fn candidate(
    raw: &[u8],
    ch: usize,
    limit: u16,
    splines: bool,
    search: bool,
) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let n = raw.len();
    let stride = 2 * ch;
    let mut decoded = raw.to_vec();
    let (mut tag, mut payload) = best(raw, 2, ch)?;
    let mut alternative = Vec::new();
    if limit > 0 {
        for c in 0..ch {
            let x: Vec<_> = raw
                .chunks_exact(stride)
                .map(|f| i16::from_le_bytes([f[2 * c], f[2 * c + 1]]))
                .collect();
            alternative.extend(channel(&x, limit, splines, search)?);
            if alternative.len() >= payload.len() {
                break;
            }
        }
        if alternative.len() < payload.len() {
            tag = 3;
            payload = alternative;
            decoded = restore(&payload, n, ch)?;
        }
    }

    let mut framed = Vec::with_capacity(payload.len() + 9);
    framed.extend((n as u32).to_le_bytes());
    framed.extend((payload.len() as u32).to_le_bytes());
    framed.push(tag);
    framed.extend(payload);
    Ok((framed, decoded))
}
fn write_stream(
    mut input: impl Read,
    mut out: impl Write,
    ch: usize,
    limit: u16,
    splines: bool,
    cap: usize,
    search: bool,
) -> io::Result<()> {
    let stride = layout(2, ch)?;
    if !(stride..=BLOCK).contains(&cap) || limit > 10000 {
        return Err(bad());
    }
    let mut h = b"BPL1".to_vec();
    h.push(ch as u8);
    h.extend(limit.to_le_bytes());
    out.write_all(&h)?;
    out.write_all(&Sha256::digest(h))?;
    let mut hash = Sha256::new();
    let cap = cap / stride * stride;
    let mut raw = Vec::with_capacity(cap);
    loop {
        raw.clear();
        input.by_ref().take(cap as u64).read_to_end(&mut raw)?;
        let n = raw.len();
        if n == 0 {
            break;
        }
        if !n.is_multiple_of(stride) {
            return Err(bad());
        }

        let mut winner = candidate(&raw, ch, limit, splines, search)?;
        if search && n >= 4096 * stride {
            let mid = n / stride / 2 * stride;
            let mut left = candidate(&raw[..mid], ch, limit, splines, true)?;
            let right = candidate(&raw[mid..], ch, limit, splines, true)?;
            if left.0.len() + right.0.len() < winner.0.len() {
                left.0.extend(right.0);
                left.1.extend(right.1);
                winner = left;
            }
        }
        hash.update(&winner.1);
        out.write_all(&winner.0)?;
    }
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&hash.finalize())?;
    out.flush()
}

/// Verify and decode BPL1. Discard output if verification fails.
pub fn decode(mut input: impl Read, mut out: impl Write) -> io::Result<()> {
    let (ch, _) = header(&mut input)?;
    let mut hash = Sha256::new();
    while let Some(data) = block(&mut input, 2, ch, super::Kind::Lossy)? {
        hash.update(&data);
        out.write_all(&data)?;
    }
    trailer(&mut input, hash)?;
    out.flush()
}
