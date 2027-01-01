//! Channel-local Rice codes. Store the initial residual literally so the
//! arbitrary DC offset doesn't determine the bit width of the whole channel.
use super::{bad, io};

pub fn encode(planes: &[u8], frames: usize) -> Vec<u8> {
    let mut dst = Vec::new();
    for row in planes.chunks_exact(2 * frames) {
        let (lo, hi) = row.split_at(frames);
        let values = || (1..frames).map(|i| u16::from_le_bytes([lo[i], hi[i]]) as usize);
        let k = (0..=15)
            .min_by_key(|&k| {
                values().map(|x| (x >> k) as u64).sum::<u64>() + (k * (frames - 1)) as u64
            })
            .unwrap();
        write_row(&mut dst, lo, hi, k);
    }
    dst
}

// Approximate the Rice width from the mean instead of scanning 16 times.
// The first residual is always a literal and must not bias this estimate.
pub fn stream_row(dst: &mut Vec<u8>, row: &[u8]) {
    let (lo, hi) = row.split_at(row.len() / 2);
    let sum: u64 = lo
        .iter()
        .zip(hi)
        .skip(1)
        .map(|(&l, &h)| u16::from_le_bytes([l, h]) as u64)
        .sum();
    let mean = sum * 3 / (2 * (lo.len() - 1).max(1) as u64);
    write_row(dst, lo, hi, mean.max(1).ilog2().min(15) as usize);
}

// Select the narrower or wider neighbor using actual quotient costs.
// floor(log2(mean)) keeps the average unary quotient below two.
pub fn adaptive_row(dst: &mut Vec<u8>, row: &[u8]) {
    let (lo, hi) = row.split_at(row.len() / 2);
    let values = || {
        lo.iter()
            .zip(hi)
            .skip(1)
            .map(|(&l, &h)| u16::from_le_bytes([l, h]) as u64)
    };
    let n = (lo.len() - 1) as u64;
    let base = (values().sum::<u64>() / n).max(1).ilog2() as usize;
    let k = (base.saturating_sub(1)..=(base + 1).min(15))
        .min_by_key(|&k| n * k as u64 + values().map(|x| x >> k).sum::<u64>())
        .unwrap();
    write_row(dst, lo, hi, k);
}

fn write_row(dst: &mut Vec<u8>, lo: &[u8], hi: &[u8], k: usize) {
    dst.extend([lo[0], hi[0], k as u8]);
    let mut bits = 0u32;
    let mut used = 0;
    for i in 1..lo.len() {
        let v = u16::from_le_bytes([lo[i], hi[i]]) as usize;
        bits |= ((v & ((1 << k) - 1)) as u32) << used;
        used += k;
        while used >= 8 {
            dst.push(bits as u8);
            bits >>= 8;
            used -= 8;
        }
        used += v >> k;
        if used >= 8 {
            dst.push(bits as u8);
            bits = 0;
            dst.resize(dst.len() + used / 8 - 1, 0);
            used %= 8;
        }
        bits |= 1 << used;
        used += 1;
        if used == 8 {
            dst.push(bits as u8);
            bits = 0;
            used = 0;
        }
    }
    if used > 0 {
        dst.push(bits as u8);
    }
}

pub fn decode(mut src: &[u8], n: usize, frames: usize) -> io::Result<Vec<u8>> {
    let input = src;
    let mut planes = vec![0; n];
    for row in planes.chunks_exact_mut(2 * frames) {
        let (lo, hi) = row.split_at_mut(frames);
        let &[a, b, k, ..] = src else {
            return Err(bad());
        };
        if k > 15 {
            return Err(bad());
        }
        lo[0] = a;
        hi[0] = b;
        src = &src[3..];
        let mut bits = 0u64;
        let mut available = 0u32;
        for i in 1..frames {
            if available < 16 && src.len() >= 6 {
                let mut bytes = [0; 8];
                bytes[..6].copy_from_slice(&src[..6]);
                bits |= u64::from_le_bytes(bytes) << available;
                src = &src[6..];
                available += 48;
            }
            while available < k as u32 {
                bits |= u64::from(*src.first().ok_or_else(bad)?) << available;
                src = &src[1..];
                available += 8;
            }
            let low = bits as u32 & ((1 << k) - 1);
            bits >>= k;
            available -= k as u32;
            let mut q = 0;
            while bits == 0 {
                q += available;
                if q > 65535 >> k {
                    return Err(bad());
                }
                bits = u64::from(*src.first().ok_or_else(bad)?);
                src = &src[1..];
                available = 8;
            }
            let zeros = bits.trailing_zeros();
            q += zeros;
            if q > 65535 >> k {
                return Err(bad());
            }
            bits >>= zeros + 1;
            available -= zeros + 1;
            [lo[i], hi[i]] = (low as u16 | ((q as u16) << k)).to_le_bytes();
        }
        // Return whole prefetched bytes and require zero padding.
        if bits & ((1 << (available % 8)) - 1) != 0 {
            return Err(bad());
        }
        let unread = (available / 8) as usize;
        let offset = src.len() + unread;
        src = &input[input.len() - offset..];
    }
    if !src.is_empty() {
        return Err(bad());
    }
    Ok(planes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_codes_and_invalid_inputs() {
        // First value 0x1234, k=0, values 0,1,2 coded as 1,01,001.
        let row = [0x34, 0, 1, 2, 0x12, 0, 0, 0];
        let encoded = encode(&row, 4);
        assert_eq!(encoded, [0x34, 0x12, 0, 0b100101]);
        assert_eq!(decode(&encoded, 8, 4).unwrap(), row);
        for bad in [
            &[0, 0, 16, 1][..],
            &[0, 0, 0, 0],
            &[0, 0, 0, 3],
            &[0, 0, 0, 1, 0],
            &[0, 0, 15, 0, 0, 2],
        ] {
            assert!(decode(bad, 4, 2).is_err());
        }
    }

    #[test]
    fn extremes_tails_and_read_ahead() {
        for frames in [1, 2, 3, 7, 8, 9, 65, 257, 4097] {
            let mut raw = vec![];
            for k in 0..=15 {
                let v: Vec<_> = (0..frames)
                    .map(|i| {
                        if i == frames / 2 {
                            65535
                        } else {
                            ((i * 7919) & (65535 >> k)) as u16
                        }
                    })
                    .collect();
                raw.extend(v.iter().map(|x| *x as u8));
                raw.extend(v.iter().map(|x| (x >> 8) as u8));
            }
            let bytes = encode(&raw, frames);
            assert_eq!(decode(&bytes, raw.len(), frames).unwrap(), raw);
            assert!(decode(&bytes[..bytes.len() - 1], raw.len(), frames).is_err());
        }
    }
}
