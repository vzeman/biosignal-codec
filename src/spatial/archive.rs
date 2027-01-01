//! Offline temporal search on Eco spatial errors. No history across blocks.
use super::Compressor;
use crate::{bad, zstd};
use std::io;

const MAX: usize = 24;

// Levinson-Durbin recursion produces every order from one autocorrelation
// sequence. Exclude the initial absolute sample and regularize zero energy.
fn fit(x: &[i16]) -> [[i8; MAX]; MAX] {
    let mut r = [0.; MAX + 1];
    for (lag, v) in r.iter_mut().enumerate() {
        *v = x
            .iter()
            .skip(lag)
            .zip(x)
            .map(|(&a, &b)| i64::from(a) * i64::from(b))
            .sum::<i64>() as f64;
    }
    let mut err = r[0] * 1.0001 + 1.;
    let mut w = [0.; MAX];
    let mut models = [[0; MAX]; MAX];
    for k in 1..=MAX {
        let gain = (r[k] - (1..k).map(|i| w[i - 1] * r[k - i]).sum::<f64>()) / err;
        let old = w;
        for i in 0..k - 1 {
            w[i] -= gain * old[k - 2 - i];
        }
        w[k - 1] = gain;
        err *= 1. - gain * gain;
        for (q, &v) in models[k - 1].iter_mut().zip(&w) {
            *q = (v * 64.).round().clamp(-128., 127.) as i8;
        }
    }
    models
}

fn unpack(planes: &[u8]) -> Vec<i16> {
    let (lo, hi) = planes.split_at(planes.len() / 2);
    lo.iter()
        .zip(hi)
        .map(|(&a, &b)| {
            let v = u16::from_le_bytes([a, b]);
            ((v >> 1) as i16) ^ -((v & 1) as i16)
        })
        .collect()
}

// The caller has already appended (or accounted for) the spatial prefix.
pub(super) fn choose(
    planes: &[u8],
    frames: usize,
    ctx: &mut Compressor,
    data: &mut Vec<u8>,
) -> io::Result<u8> {
    let prefix = data.len();
    data.extend_from_slice(ctx.compress(planes)?);
    let mut tag = 24;
    let ch = planes.len() / 2 / frames;
    if frames < 3 || data.len() <= prefix + ch + 1 {
        return Ok(tag);
    }
    let errors = unpack(planes);
    let models: Vec<_> = errors
        .chunks_exact(frames)
        .map(|row| fit(&row[1..]))
        .collect();
    let mut packed = vec![0; planes.len()];
    let mut acc = vec![0i32; frames];
    for k in 1..=MAX.min(frames - 2) {
        let (lo, hi) = packed.split_at_mut(errors.len());
        if prefix + 1 + k * ch >= data.len() {
            break;
        }
        for (c, row) in errors.chunks_exact(frames).enumerate() {
            acc.fill(32);
            // 24 products of i8 and i16 fit in i32. Frame zero is never
            // used as a lag. Missing history contributes zero.
            for (lag, &q) in models[c][k - 1][..k].iter().enumerate() {
                if q == 0 {
                    continue;
                }
                for (a, &x) in acc[lag + 2..].iter_mut().zip(&row[1..]) {
                    *a += i32::from(q) * i32::from(x);
                }
            }
            super::split_planes(
                row,
                &acc,
                &mut lo[c * frames..(c + 1) * frames],
                &mut hi[c * frames..(c + 1) * frames],
            );
        }
        let compressed = ctx.compress(&packed)?;
        if prefix + 1 + ch * k + compressed.len() < data.len() {
            tag = 27;
            data.truncate(prefix);
            data.push(k as u8);
            for model in &models {
                data.extend(model[k - 1][..k].iter().map(|&q| q as u8));
            }
            data.extend_from_slice(compressed);
        }
    }
    Ok(tag)
}

pub(super) fn decode(src: &[u8], n: usize, ch: usize) -> io::Result<Vec<i16>> {
    let (&order, src) = src.split_first().ok_or_else(bad)?;
    let k = order as usize;
    let frames = n / 2 / ch;
    if !(1..=MAX).contains(&k) || frames < k + 2 {
        return Err(bad());
    }
    let (weights, payload) = src.split_at_checked(k * ch).ok_or_else(bad)?;
    let mut errors = unpack(&zstd(payload, n, false)?);
    for (row, terms) in errors.chunks_exact_mut(frames).zip(weights.chunks_exact(k)) {
        // A transposed FIR keeps pending contributions for future samples.
        // Fixed lengths let LLVM vectorize the state updates.
        macro_rules! dispatch {
            ($($order:literal),*) => {match k {
                $($order=>restore_row::<$order>(&mut row[1..],terms),)*
                _=>return Err(bad()),
            }}
        }
        dispatch!(
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24
        );
    }
    Ok(errors)
}

fn restore_row<const K: usize>(row: &mut [i16], terms: &[u8]) {
    let q: [i32; K] = std::array::from_fn(|i| i32::from(terms[i] as i8));
    let mut state = [0i32; K];
    for x in row {
        *x = x.wrapping_add(((state[0] + 32) >> 6) as i16);
        let v = i32::from(*x);
        for j in 0..K - 1 {
            state[j] = state[j + 1] + q[j] * v;
        }
        state[K - 1] = q[K - 1] * v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_matches_direct_prediction_at_every_order() {
        let x: Vec<i16> = (0..515).map(|i| (i as i16).wrapping_mul(31213)).collect();
        for order in 1..=MAX {
            let weights: Vec<_> = (0..order).map(|i| [127, -128, 13, -1][i % 4]).collect();
            let mut planes = vec![0; 2 * x.len()];
            let (lo, hi) = planes.split_at_mut(x.len());
            for (i, &sample) in x.iter().enumerate() {
                let history = &x[1.min(i)..i];
                let p = weights
                    .iter()
                    .zip(history.iter().rev())
                    .fold(32i32, |a, (&q, &d)| a + q * i32::from(d));
                let v = sample.wrapping_sub((p >> 6) as i16);
                [lo[i], hi[i]] = ((v << 1) ^ (v >> 15)).to_le_bytes();
            }
            let mut src = vec![order as u8];
            src.extend(weights.iter().map(|&v| v as u8));
            src.extend(zstd(&planes, planes.len() + 65536, true).unwrap());
            assert_eq!(decode(&src, planes.len(), 1).unwrap(), x);
            assert!(decode(&src[..order], planes.len(), 1).is_err());
            assert!(decode(&src, 2 * (order + 1), 1).is_err());
        }
        for order in [0, 25, 255] {
            assert!(decode(&[order], 4096, 1).is_err());
        }
    }
}
