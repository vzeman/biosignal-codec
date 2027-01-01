//! Optional BPX1 lossless transforms for 16- and 32-bit words.
use super::*;

fn codes(raw: &[u8], w: usize, ch: usize, mode: u8, reverse: bool) -> Vec<u8> {
    let frames = raw.len() / (w * ch);
    let mut out = vec![0; raw.len()];
    let shift = 32 - 8 * w;
    let mask = u32::MAX >> shift;
    for c in 0..ch {
        let (mut prev, mut older) = (0u32, 0u32);
        for i in 0..frames {
            let pos = (i * ch + c) * w;
            let plane = c * w * frames + i;
            let mut v = 0u32;
            for b in 0..w {
                v |= (raw[if reverse { plane + b * frames } else { pos + b }] as u32) << (8 * b);
            }
            let mut reference = 0;
            if mode == 5 && c > 0 {
                let src = if reverse { &out[..] } else { raw };
                for b in 0..w {
                    reference |= (src[i * ch * w + b] as u32) << (8 * b);
                }
            }
            let pred = if mode == 4 {
                prev.wrapping_mul(2).wrapping_sub(older)
            } else {
                prev
            };
            let (x, code) = if reverse {
                let x = if mode == 6 {
                    v ^ prev
                } else {
                    pred.wrapping_add((v >> 1) ^ 0u32.wrapping_sub(v & 1)) & mask
                };
                (x, x.wrapping_add(reference))
            } else {
                let x = v.wrapping_sub(reference) & mask;
                let d = ((x.wrapping_sub(pred) << shift) as i32) >> shift;
                (
                    x,
                    if mode == 6 {
                        x ^ prev
                    } else {
                        ((d << 1) ^ (d >> 31)) as u32
                    },
                )
            };
            older = prev;
            prev = x;
            for b in 0..w {
                out[if reverse { pos + b } else { plane + b * frames }] = (code >> (8 * b)) as u8;
            }
        }
    }
    out
}

// Pack groups of 128 low-plane bytes. High planes often consist of zero runs.
fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for group in data.chunks(128) {
        let bits = 8 - group.iter().max().unwrap().leading_zeros();
        out.push(bits as u8);
        let (mut acc, mut used) = (0u16, 0);
        for &v in group {
            acc |= (v as u16) << used;
            used += bits;
            if used >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                used -= 8;
            }
        }
        if used > 0 {
            out.push(acc as u8);
        }
    }
    out
}
fn unpack(mut src: &[u8], n: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; n];
    for group in out.chunks_mut(128) {
        let bits = *src.first().ok_or_else(bad)?;
        if bits > 8 {
            return Err(bad());
        }
        src = &src[1..];
        let (mut acc, mut used) = (0u16, 0);
        for v in group {
            if used < bits {
                acc |= (*src.first().ok_or_else(bad)? as u16) << used;
                src = &src[1..];
                used += 8;
            }
            *v = (acc & ((1 << bits) - 1)) as u8;
            acc >>= bits;
            used -= bits;
        }
        if acc != 0 {
            return Err(bad());
        }
    }
    if !src.is_empty() {
        return Err(bad());
    }
    Ok(out)
}

pub(super) fn restore(src: &[u8], n: usize, w: usize, ch: usize, tag: u8) -> io::Result<Vec<u8>> {
    if !matches!(w, 2 | 4) || !n.is_multiple_of(w * ch) {
        return Err(bad());
    }
    let bytes = if tag >= 16 {
        unrice(src, n)?
    } else if tag >= 8 {
        unpack(src, n)?
    } else {
        zstd(src, n, false)?
    };
    let mode = tag % 8;
    if mode == 2 {
        return Ok(transform(&bytes, w, ch, true));
    }
    Ok(codes(&bytes, w, ch, mode, true))
}

pub(super) fn choose(raw: &[u8], w: usize, ch: usize, dense: bool) -> io::Result<(u8, Vec<u8>)> {
    let mut winner = best(raw, w, ch)?;
    if !matches!(w, 2 | 4) || !raw.len().is_multiple_of(w * ch) {
        return Ok(winner);
    }
    for mode in [2, 4, 5, 6] {
        if mode == 5 && ch == 1 {
            continue;
        }
        let data = if mode == 2 {
            transform(raw, w, ch, false)
        } else {
            codes(raw, w, ch, mode, false)
        };
        if mode != 2 {
            let compressed = zstd(&data, data.len() + 65536, true)?;
            if compressed.len() < winner.1.len() {
                winner = (mode, compressed);
            }
        }
        if dense {
            let coded = rice(&data);
            if coded.len() < winner.1.len() {
                winner = (mode + 16, coded);
            }
        }
        let packed = pack(&data);
        if packed.len() < winner.1.len() {
            winner = (mode + 8, packed);
        }
    }
    Ok(winner)
}

// Each partition is byte aligned. k=8 is a literal escape.
fn rice(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for group in data.chunks(128) {
        let mut best = (group.len() * 8, 8u8);
        for k in 0..8u8 {
            let cost = group.len() * (1 + k as usize)
                + group.iter().map(|v| (v >> k) as usize).sum::<usize>();
            if cost < best.0 {
                best = (cost, k);
            }
        }
        let (bits, k) = best;
        out.push(k);
        if k == 8 {
            out.extend(group);
            continue;
        }
        let start = out.len();
        out.resize(start + bits.div_ceil(8), 0);
        let mut pos = 0usize;
        for v in group {
            pos += (v >> k) as usize;
            out[start + pos / 8] |= 1 << (pos % 8);
            pos += 1;
            for b in 0..k {
                out[start + pos / 8] |= ((v >> b) & 1) << (pos % 8);
                pos += 1;
            }
        }
    }
    out
}
fn unrice(mut src: &[u8], n: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; n];
    for group in out.chunks_mut(128) {
        let k = *src.first().ok_or_else(bad)?;
        src = &src[1..];
        if k > 8 {
            return Err(bad());
        }
        if k == 8 {
            let len = group.len();
            group.copy_from_slice(src.get(..len).ok_or_else(bad)?);
            src = &src[len..];
            continue;
        }
        let mut pos = 0usize;
        let mut bit = || -> io::Result<u8> {
            let v = (*src.get(pos / 8).ok_or_else(bad)? >> (pos % 8)) & 1;
            pos += 1;
            Ok(v)
        };
        for v in group {
            let mut q = 0u8;
            while bit()? == 0 {
                if q == u8::MAX >> k {
                    return Err(bad());
                }
                q += 1;
            }
            *v = q << k;
            for b in 0..k {
                *v |= bit()? << b;
            }
        }
        if !pos.is_multiple_of(8) && src[pos / 8] >> (pos % 8) != 0 {
            return Err(bad());
        }
        src = &src[pos.div_ceil(8)..];
    }
    if !src.is_empty() {
        return Err(bad());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_transforms() {
        for w in [2, 4] {
            for ch in [1, 3, 17] {
                let raw: Vec<u8> = (0usize..257 * w * ch)
                    .map(|i| (i.wrapping_mul(137) ^ i.rotate_left(5)) as u8)
                    .collect();
                for mode in [4, 5, 6] {
                    let data = codes(&raw, w, ch, mode, false);
                    assert_eq!(codes(&data, w, ch, mode, true), raw);
                    for bytes in [&data[..], &[0; 257], &[1; 259], &[255; 399]] {
                        let p = pack(bytes);
                        let r = rice(bytes);
                        assert_eq!(unpack(&p, bytes.len()).unwrap(), bytes);
                        assert_eq!(unrice(&r, bytes.len()).unwrap(), bytes);
                        assert!(unpack(&p[..p.len() - 1], bytes.len()).is_err());
                        assert!(unrice(&r[..r.len() - 1], bytes.len()).is_err());
                    }
                }
            }
        }
    }
}
