//! BPX1 method 7. Only the encoder fits weights. The inverse is integer-only.
mod archive;
pub(crate) mod device;
mod huffman;
pub mod trained;
use super::{
    bad, best,
    spatial_search::{order, Compressor},
    zstd, SpatialMode,
};
use std::io;

const LIMIT: usize = 4;
type Term = (usize, i32);

// Cholesky projections onto successively selected predictors. The remaining
// covariance and variance give the reduction in squared error for each choice.
fn fit(gram: &[Vec<f64>], c: usize) -> Vec<Term> {
    let mut projections = vec![[0.0; LIMIT]; c + 1];
    let mut chosen = Vec::new();
    let dot = |a: &[f64; LIMIT], b: &[f64; LIMIT]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    for k in 0..LIMIT.min(c) {
        let mut best = None;
        let mut score = 0.001 * gram[c][c];
        for j in 0..c {
            if chosen.contains(&j) {
                continue;
            }
            let col = &projections[j];
            let cov = gram[c][j] - dot(col, &projections[c]);
            let var = (gram[j][j] - dot(col, col)).max(1e-10);
            let gain = cov * cov / var;
            if gain > score {
                score = gain;
                best = Some((j, var.sqrt()));
            }
        }
        let Some((j, scale)) = best else { break };
        let basis = projections[j];
        for (i, col) in projections.iter_mut().enumerate() {
            col[k] = (gram[j][i] - dot(col, &basis)) / scale;
        }
        chosen.push(j);
    }
    // Back solve in the original (non-orthogonal) channel basis.
    let mut weights = projections[c];
    for (k, &j) in chosen.iter().enumerate().rev() {
        let w = weights[k] / projections[j][k];
        weights[k] = w;
        for (a, b) in weights[..k].iter_mut().zip(projections[j]) {
            *a -= w * b;
        }
    }
    chosen
        .into_iter()
        .zip(weights)
        .filter_map(|(j, w)| {
            let q = (64.0 * w).round_ties_even().clamp(-128., 127.) as i32;
            (q != 0).then_some((j, q))
        })
        .collect()
}

// Four products of signed 16-bit deltas by signed bytes fit in i32.
fn predict(delta: &[i16], terms: &[Term], acc: &mut [i32]) {
    acc.fill(32);
    let frames = acc.len();
    for &(j, q) in terms {
        let src = &delta[j * frames..(j + 1) * frames];
        for (a, &v) in acc.iter_mut().zip(src) {
            *a += i32::from(v) * q;
        }
    }
}

pub(super) fn choose(
    raw: &[u8],
    ch: usize,
    mode: SpatialMode,
    mut ctx: Option<&mut Compressor>,
) -> io::Result<(u8, Vec<u8>)> {
    let enhanced = matches!(mode, SpatialMode::Adaptive | SpatialMode::Packed);
    let packed = mode == SpatialMode::Packed;
    let mode = if enhanced { SpatialMode::Global } else { mode };
    let base = best(raw, 2, ch)?;
    if ch < 2 || !raw.len().is_multiple_of(2 * ch) || base.1.len() <= ch {
        return Ok(base);
    }
    let frames = raw.len() / (2 * ch);
    let mut delta = vec![0i16; raw.len() / 2];
    let mut gram = vec![vec![0.; ch]; ch];
    let mut trace = 0.;
    for c in 0..ch {
        let mut last = 0i16;
        let row = &mut delta[c * frames..(c + 1) * frames];
        for (d, f) in row.iter_mut().zip(raw.chunks_exact(2 * ch)) {
            let v = i16::from_le_bytes([f[2 * c], f[2 * c + 1]]);
            *d = v.wrapping_sub(last);
            last = v;
        }
        let x = &delta[c * frames..(c + 1) * frames];
        for (j, y) in delta.chunks_exact(frames).take(c + 1).enumerate() {
            let v = x
                .iter()
                .zip(y)
                .map(|(&a, &b)| i64::from(a) * i64::from(b))
                .sum::<i64>() as f64;
            gram[c][j] = v;
            gram[j][c] = v;
        }
        trace += gram[c][c];
    }
    let ridge = (trace / ch as f64 * 1e-5).max(1.);
    for (i, row) in gram.iter_mut().enumerate() {
        row[i] += ridge;
    }
    let mut winner = base;
    let mut models: Vec<_> = (0..ch).map(|c| fit(&gram, c)).collect();
    let (meta, planes) = residuals(&delta, &models, &[]);
    let compressed = zstd(&planes, raw.len() + 65536, true)?;
    consider(&mut winner, 7, &meta, &compressed);
    if let Some(ctx) = ctx.as_mut() {
        consider(&mut winner, 7, &meta, ctx.compress(&planes)?);
        if matches!(
            mode,
            SpatialMode::Search | SpatialMode::Ordered | SpatialMode::Global
        ) {
            refine(&delta, &mut models, ctx)?;
            let (meta, planes) = residuals(&delta, &models, &[]);
            consider(&mut winner, 7, &meta, ctx.compress(&planes)?);
        }
        if matches!(mode, SpatialMode::Ordered | SpatialMode::Global) {
            let perm = order(&gram);
            let matrix: Vec<Vec<_>> = perm
                .iter()
                .map(|&i| perm.iter().map(|&j| gram[i][j]).collect())
                .collect();
            let reordered: Vec<_> = perm
                .iter()
                .flat_map(|&i| delta[i * frames..(i + 1) * frames].iter().copied())
                .collect();
            let mut models: Vec<_> = (0..ch).map(|c| fit(&matrix, c)).collect();
            let prefix: Vec<_> = perm.iter().map(|&i| i as u8).collect();
            let (meta, planes) = residuals(&reordered, &models, &prefix);
            consider(&mut winner, 8, &meta, ctx.compress(&planes)?);
            refine(&reordered, &mut models, ctx)?;
            let (meta, planes) = residuals(&reordered, &models, &prefix);
            consider(&mut winner, 8, &meta, ctx.compress(&planes)?);
        }
        if mode == SpatialMode::Global {
            global_order(&mut winner, &gram, &delta, ctx)?;
        }
        if matches!(mode, SpatialMode::Window | SpatialMode::Global) {
            window_search(&mut winner, raw.len(), ch, ctx)?;
        }
        if enhanced && frames > 1 {
            robust(&mut winner, &mut gram, &delta, ctx, packed)?;
        }
        if matches!(mode, SpatialMode::Ans | SpatialMode::JointAns) {
            consider(
                &mut winner,
                15,
                &meta,
                &super::rans::encode(&planes, frames),
            );
        }
        if matches!(
            mode,
            SpatialMode::Joint | SpatialMode::JointAns | SpatialMode::Wavelet
        ) {
            let mut transformed = planes;
            let mut header = meta;
            let wave = mode == SpatialMode::Wavelet;
            let mut weights = vec![0; 2 * ch];
            super::temporal::apply(
                &mut transformed,
                frames,
                (!wave).then_some(&mut weights),
                false,
            );
            if !wave {
                header.extend(weights);
            }
            consider(
                &mut winner,
                if wave { 11 } else { 9 },
                &header,
                ctx.compress(&transformed)?,
            );
            if mode == SpatialMode::JointAns {
                consider(
                    &mut winner,
                    16,
                    &header,
                    &super::rans::encode(&transformed, frames),
                );
            }
        }
    }
    Ok(winner)
}

// Compare complete permutations, including their channel maps. This is a
// bounded whole-block search, not an exhaustive enumeration of ch! orders.
fn global_order(
    winner: &mut (u8, Vec<u8>),
    gram: &[Vec<f64>],
    delta: &[i16],
    ctx: &mut Compressor,
) -> io::Result<()> {
    let ch = gram.len();
    let frames = delta.len() / ch;
    let mut by_energy: Vec<_> = (0..ch).collect();
    by_energy.sort_by(|&a, &b| gram[a][a].total_cmp(&gram[b][b]));
    let mut reverse = order(gram);
    reverse.reverse();
    let mut orders = vec![reverse, (0..ch).rev().collect(), by_energy.clone()];
    by_energy.reverse();
    orders.push(by_energy);
    for perm in orders {
        let matrix: Vec<Vec<_>> = perm
            .iter()
            .map(|&i| perm.iter().map(|&j| gram[i][j]).collect())
            .collect();
        let data: Vec<_> = perm
            .iter()
            .flat_map(|&j| delta[j * frames..(j + 1) * frames].iter().copied())
            .collect();
        let models: Vec<_> = (0..ch).map(|c| fit(&matrix, c)).collect();
        let prefix: Vec<_> = perm.iter().map(|&j| j as u8).collect();
        let (meta, planes) = residuals(&data, &models, &prefix);
        consider(winner, 8, &meta, ctx.compress(&planes)?);
    }
    Ok(())
}

fn window_search(
    winner: &mut (u8, Vec<u8>),
    n: usize,
    ch: usize,
    ctx: &mut Compressor,
) -> io::Result<()> {
    let tag = winner.0;
    if !matches!(tag, 7 | 8) {
        return Ok(());
    }
    let mut pos = if tag == 8 { ch } else { 0 };
    for _ in 0..ch {
        pos += 1 + 2 * winner.1[pos] as usize;
    }
    let header = winner.1[..pos].to_vec();
    let planes = zstd(&winner.1[pos..], n, false)?;
    for window in [13, 14, 15, 16, 17, 20] {
        for hash in [8, 12, 16, 19] {
            ctx.window(window, hash)?;
            consider(winner, tag, &header, ctx.compress(&planes)?);
        }
    }
    ctx.window(0, 15)
}

fn consider(winner: &mut (u8, Vec<u8>), tag: u8, meta: &[u8], compressed: &[u8]) {
    if meta.len() + compressed.len() < winner.1.len() {
        winner.0 = tag;
        winner.1.clear();
        winner.1.extend(meta);
        winner.1.extend(compressed);
    }
}

fn channel_planes(row: &[i16], acc: &[i32], planes: &mut [u8]) {
    let (lo, hi) = planes.split_at_mut(row.len());
    split_planes(row, acc, lo, hi);
}
fn split_planes(row: &[i16], acc: &[i32], lo: &mut [u8], hi: &mut [u8]) {
    for i in 0..row.len() {
        let d = row[i].wrapping_sub((acc[i] >> 6) as i16);
        [lo[i], hi[i]] = ((d << 1) ^ (d >> 15)).to_le_bytes();
    }
}

fn residuals(delta: &[i16], models: &[Vec<Term>], prefix: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let frames = delta.len() / models.len();
    let mut meta = prefix.to_vec();
    let mut planes = vec![0; 2 * delta.len()];
    let mut acc = vec![0; frames];
    for (c, terms) in models.iter().enumerate() {
        meta.push(terms.len() as u8);
        for &(j, q) in terms {
            meta.extend([j as u8, q as u8]);
        }
        predict(delta, terms, &mut acc);
        channel_planes(
            &delta[c * frames..(c + 1) * frames],
            &acc,
            &mut planes[2 * c * frames..],
        );
    }
    (meta, planes)
}

// Coordinate search uses compressed channel bytes as a proxy. The final
// competition above always measures the complete block including metadata.
fn refine(delta: &[i16], models: &mut [Vec<Term>], ctx: &mut Compressor) -> io::Result<()> {
    let frames = delta.len() / models.len();
    let mut acc = vec![0; frames];
    let mut planes = vec![0; 2 * frames];
    for (terms, row) in models.iter_mut().zip(delta.chunks_exact(frames)) {
        if terms.is_empty() {
            continue;
        }
        let mut cost = |terms: &[Term]| -> io::Result<usize> {
            predict(delta, terms, &mut acc);
            channel_planes(row, &acc, &mut planes);
            Ok(ctx.compress(&planes)?.len() + 2 * terms.iter().filter(|t| t.1 != 0).count())
        };
        let mut size = cost(terms)?;
        for k in 0..terms.len() {
            let q = terms[k].1;
            let mut best = q;
            for v in [0, q - 2, q - 1, q + 1, q + 2] {
                if !(-128..=127).contains(&v) {
                    continue;
                }
                terms[k].1 = v;
                let candidate = cost(terms)?;
                if candidate < size {
                    best = v;
                    size = candidate;
                }
            }
            terms[k].1 = best;
        }
        terms.retain(|t| t.1 != 0);
    }
    Ok(())
}

type Parsed<'a> = (Option<&'a [u8]>, Vec<(usize, [Term; LIMIT])>, &'a [u8]);
fn parse_model(mut src: &[u8], ch: usize, tag: u8) -> io::Result<Parsed<'_>> {
    let permutation = if matches!(tag, 8 | 23..=27) {
        let perm = src.get(..ch).ok_or_else(bad)?;
        let mut seen = [false; 256];
        for &v in perm {
            let j = v as usize;
            if j >= ch || seen[j] {
                return Err(bad());
            }
            seen[j] = true;
        }
        src = &src[ch..];
        Some(perm)
    } else {
        None
    };
    let mut models = Vec::with_capacity(ch);
    for c in 0..ch {
        let count = *src.first().ok_or_else(bad)? as usize;
        if count > LIMIT || count > c || src.len() < 1 + 2 * count {
            return Err(bad());
        }
        let mut terms = [(0, 0); LIMIT];
        for k in 0..count {
            let j = src[1 + 2 * k] as usize;
            if j >= c || terms[..k].iter().any(|&(r, _)| r == j) {
                return Err(bad());
            }
            terms[k] = (j, i32::from(src[2 + 2 * k] as i8));
        }
        models.push((count, terms));
        src = &src[1 + 2 * count..];
    }
    Ok((permutation, models, src))
}

pub(super) fn restore(
    src: &[u8],
    n: usize,
    ch: usize,
    out: Vec<u8>,
    tag: u8,
) -> io::Result<Vec<u8>> {
    restore_cached(src, n, ch, out, tag, None)
}

fn restore_cached(
    mut src: &[u8],
    n: usize,
    ch: usize,
    mut out: Vec<u8>,
    tag: u8,
    books: Option<&[huffman::Book]>,
) -> io::Result<Vec<u8>> {
    if !n.is_multiple_of(2 * ch) {
        return Err(bad());
    }
    let (permutation, models, rest) = parse_model(src, ch, tag)?;
    src = rest;
    let frames = n / (2 * ch);
    let mut weights = if matches!(tag, 9 | 16) {
        let bytes = src.get(..2 * ch).ok_or_else(bad)?.to_vec();
        src = &src[2 * ch..];
        Some(bytes)
    } else {
        None
    };
    let table = matches!(tag, 25 | 26);
    let mut planes = if table || tag == 27 {
        vec![]
    } else if tag == 23 {
        super::rice::decode(src, n, frames)?
    } else if matches!(tag, 15 | 16) {
        super::rans::decode(src, n, frames)?
    } else {
        zstd(src, n, false)?
    };
    if matches!(tag, 9 | 11 | 16) {
        super::temporal::apply(&mut planes, frames, weights.as_deref_mut(), true);
    }
    let mut delta = if tag == 27 {
        archive::decode(src, n, ch)?
    } else if table {
        huffman::decode(src, ch, frames, tag == 26, books)?
    } else {
        vec![0i16; n / 2]
    };
    let mut acc = vec![0; frames];
    for (c, (count, terms)) in models.iter().enumerate() {
        predict(&delta, &terms[..*count], &mut acc);
        if table || tag == 27 {
            for (x, a) in delta[c * frames..(c + 1) * frames].iter_mut().zip(&acc) {
                *x = x.wrapping_add((a >> 6) as i16);
            }
            continue;
        }
        let (lo, hi) = if tag == 24 {
            let (low, high) = planes.split_at(n / 2);
            (&low[c * frames..], &high[c * frames..])
        } else {
            planes[c * 2 * frames..].split_at(frames)
        };
        let row = &mut delta[c * frames..(c + 1) * frames];
        for i in 0..frames {
            let v = u16::from_le_bytes([lo[i], hi[i]]);
            let d = ((v >> 1) as i16) ^ -((v & 1) as i16);
            row[i] = d.wrapping_add((acc[i] >> 6) as i16);
        }
    }
    out.resize(n, 0);
    #[cfg(all(
        target_arch = "aarch64",
        target_feature = "neon",
        target_endian = "little",
        not(feature = "portable")
    ))]
    if ch.is_multiple_of(8) {
        transpose(&delta, &mut out, ch, frames, permutation);
        return Ok(out);
    }
    for (c, row) in delta.chunks_exact(frames).enumerate() {
        let c = permutation.map_or(c, |p| p[c] as usize);
        interleave(row, &mut out, c, ch);
    }
    Ok(out)
}

// Inclusive prefix sum, preserving wraparound at 16 bits. Carry only the
// last lane into the next vector. Scalar path also handles the tail.
fn interleave(row: &[i16], out: &mut [u8], c: usize, ch: usize) {
    let mut prev = 0i16;
    let mut frames = out.chunks_exact_mut(2 * ch);
    #[cfg(all(
        target_arch = "aarch64",
        target_feature = "neon",
        not(feature = "portable")
    ))]
    let row = {
        use std::arch::aarch64::*;
        let (groups, tail) = row.as_chunks::<8>();
        for group in groups {
            let mut sums = [0i16; 8];
            // SAFETY: NEON is enabled and each load/store spans eight i16 lanes.
            unsafe {
                let zero = vdupq_n_s16(0);
                let mut v = vld1q_s16(group.as_ptr());
                v = vaddq_s16(v, vextq_s16::<7>(zero, v));
                v = vaddq_s16(v, vextq_s16::<6>(zero, v));
                v = vaddq_s16(v, vextq_s16::<4>(zero, v));
                vst1q_s16(sums.as_mut_ptr(), vaddq_s16(v, vdupq_n_s16(prev)));
            }
            prev = sums[7];
            for v in sums {
                frames.next().unwrap()[2 * c..2 * c + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        tail
    };
    for (frame, &d) in frames.by_ref().zip(row) {
        prev = prev.wrapping_add(d);
        frame[2 * c..2 * c + 2].copy_from_slice(&prev.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interleave_matches_wrapping_scalar_for_every_tail() {
        let row: Vec<_> = (0..1031)
            .map(|i| [i16::MIN, i16::MAX, 123, -32766, 999][i % 5])
            .collect();
        for n in 0..=row.len() {
            let mut out = vec![0; 6 * n];
            interleave(&row[..n], &mut out, 1, 3);
            let mut prev = 0i16;
            for (f, d) in out.chunks_exact(6).zip(&row) {
                prev = prev.wrapping_add(*d);
                assert_eq!(&f[2..4], &prev.to_le_bytes());
                assert_eq!(f[..2], [0, 0]);
                assert_eq!(f[4..], [0, 0]);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn forced_temporal_and_ans_payloads() {
    // Exercise every inverse even if the encoder prefers a fallback on real data.
    let frames = 257;
    let ch = 3;
    let raw: Vec<u8> = (0..frames * ch * 2)
        .map(|i| (i * 137 + i / 31) as u8)
        .collect();
    let orig = super::transform(&raw, 2, ch, false);
    for tag in [9, 11, 15, 16] {
        let mut planes = orig.clone();
        let mut meta = vec![0; ch];
        let mut weights = vec![0; 2 * ch];
        if tag != 15 {
            super::temporal::apply(
                &mut planes,
                frames,
                (tag != 11).then_some(&mut weights),
                false,
            );
            if tag != 11 {
                meta.extend(weights);
            }
        }
        let payload = if tag >= 15 {
            super::rans::encode(&planes, frames)
        } else {
            zstd(&planes, planes.len() + 65536, true).unwrap()
        };
        meta.extend(payload);
        assert_eq!(restore(&meta, raw.len(), ch, vec![], tag).unwrap(), raw);
        for n in [0, 2, 4, meta.len() - 1] {
            assert!(restore(&meta[..n], raw.len(), ch, vec![], tag).is_err());
        }
        meta.push(0);
        assert!(restore(&meta, raw.len(), ch, vec![], tag).is_err());
    }
}

// Choose one candidate cut at the strongest change in mean absolute slope.
// Evaluate the actual bytes of both children before committing to a cut.
pub(super) fn boundary(raw: &[u8], ch: usize) -> Option<usize> {
    let stride = 2 * ch;
    let frames = raw.len() / stride;
    if frames < 512 || !raw.len().is_multiple_of(stride) {
        return None;
    }
    let mut energy = [0u64; 8];
    for (i, pair) in raw
        .chunks_exact(stride)
        .zip(raw.chunks_exact(stride).skip(1))
        .enumerate()
    {
        for (x, y) in pair
            .0
            .as_chunks::<2>()
            .0
            .iter()
            .zip(pair.1.as_chunks::<2>().0)
        {
            energy[i * 8 / frames] += u64::from(
                i16::from_le_bytes(*x)
                    .wrapping_sub(i16::from_le_bytes(*y))
                    .unsigned_abs(),
            );
        }
    }
    let cut = (2..=6).max_by_key(|&i| energy[i - 1].abs_diff(energy[i]))?;
    let (a, b) = (energy[cut - 1], energy[cut]);
    (a.abs_diff(b) * 8 > a.min(b)).then_some((cut * frames).div_ceil(8) * stride)
}

// Ignore the first delta (an absolute sample) when fitting. Choose the most
// predictable channels first using their deviation from the common average.
fn robust(
    winner: &mut (u8, Vec<u8>),
    gram: &mut [Vec<f64>],
    delta: &[i16],
    ctx: &mut Compressor,
    packed: bool,
) -> io::Result<()> {
    let ch = gram.len();
    let frames = delta.len() / ch;
    for (i, row) in gram.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v -= f64::from(delta[i * frames]) * f64::from(delta[j * frames]);
        }
    }
    let mut mean = vec![0i32; frames];
    for row in delta.chunks_exact(frames) {
        for (m, &v) in mean.iter_mut().zip(row) {
            *m += i32::from(v);
        }
    }
    let mut perm: Vec<_> = (0..ch).collect();
    perm.sort_by_cached_key(|&i| {
        delta[i * frames..(i + 1) * frames]
            .iter()
            .zip(&mean)
            .skip(1)
            .map(|(&v, &m)| u64::from((i32::from(v) * ch as i32 - m).unsigned_abs()))
            .sum::<u64>()
    });
    let mut candidate = (0, vec![]);
    for order in [perm, order(gram)] {
        let matrix: Vec<Vec<_>> = order
            .iter()
            .map(|&i| order.iter().map(|&j| gram[i][j]).collect())
            .collect();
        let data: Vec<_> = order
            .iter()
            .flat_map(|&i| delta[i * frames..(i + 1) * frames].iter().copied())
            .collect();
        let prefix: Vec<_> = order.iter().map(|&i| i as u8).collect();
        let models: Vec<_> = (0..ch).map(|c| fit(&matrix, c)).collect();
        let (meta, planes) = residuals(&data, &models, &prefix);
        let encoded = ctx.compress(&planes)?;
        if candidate.0 == 0 || meta.len() + encoded.len() < candidate.1.len() {
            candidate = (8, [&meta[..], encoded].concat());
        }
        if packed {
            consider(winner, 23, &meta, &super::rice::encode(&planes, frames));
        }
    }
    window_search(&mut candidate, delta.len() * 2, ch, ctx)?;
    if candidate.1.len() < winner.1.len() {
        *winner = candidate;
    }
    Ok(())
}
// Fuse integration with an 8x8 transpose. The channel map is inverted once,
// so each store writes 16 adjacent output bytes in original electrode order.
#[cfg(all(
    target_arch = "aarch64",
    target_feature = "neon",
    target_endian = "little",
    not(feature = "portable")
))]
fn transpose(delta: &[i16], out: &mut [u8], ch: usize, frames: usize, permutation: Option<&[u8]>) {
    use std::arch::aarch64::*;
    let mut index = [0; 256];
    for c in 0..ch {
        index[permutation.map_or(c, |p| p[c] as usize)] = c;
    }
    for c in (0..ch).step_by(8) {
        let rows: [&[i16]; 8] = std::array::from_fn(|j| {
            let k = index[c + j];
            &delta[k * frames..(k + 1) * frames]
        });
        let mut carry = [0i16; 8];
        let end = frames / 8 * 8;
        for t in (0..end).step_by(8) {
            // SAFETY: NEON is enabled. Every row has at least t+8 samples.
            // Each output slice is checked to contain one complete vector.
            unsafe {
                let zero = vdupq_n_s16(0);
                let v: [int16x8_t; 8] = std::array::from_fn(|j| {
                    let mut a = vld1q_s16(rows[j][t..].as_ptr());
                    a = vaddq_s16(a, vextq_s16::<7>(zero, a));
                    a = vaddq_s16(a, vextq_s16::<6>(zero, a));
                    a = vaddq_s16(a, vextq_s16::<4>(zero, a));
                    a = vaddq_s16(a, vdupq_n_s16(carry[j]));
                    carry[j] = vgetq_lane_s16::<7>(a);
                    a
                });
                for half in 0..2 {
                    let pairs: [int32x4_t; 4] = std::array::from_fn(|j| {
                        let (a, b) = (v[2 * j], v[2 * j + 1]);
                        vreinterpretq_s32_s16(if half == 0 {
                            vzip1q_s16(a, b)
                        } else {
                            vzip2q_s16(a, b)
                        })
                    });
                    for part in 0..2 {
                        let group = |a, b| {
                            vreinterpretq_s64_s32(if part == 0 {
                                vzip1q_s32(a, b)
                            } else {
                                vzip2q_s32(a, b)
                            })
                        };
                        let a = group(pairs[0], pairs[1]);
                        let b = group(pairs[2], pairs[3]);
                        for (j, w) in [vzip1q_s64(a, b), vzip2q_s64(a, b)].into_iter().enumerate() {
                            let offset = ((t + half * 4 + part * 2 + j) * ch + c) * 2;
                            vst1q_u8(
                                out[offset..offset + 16].as_mut_ptr(),
                                vreinterpretq_u8_s64(w),
                            );
                        }
                    }
                }
            }
        }
        for (t, frame) in out.chunks_exact_mut(2 * ch).enumerate().skip(end) {
            for j in 0..8 {
                carry[j] = carry[j].wrapping_add(rows[j][t]);
                let offset = (c + j) * 2;
                frame[offset..offset + 2].copy_from_slice(&carry[j].to_le_bytes());
            }
        }
    }
}

#[test]
fn packed_inverse_permutation_and_tails() {
    for frames in 1..=33 {
        let ch = 16;
        let order: Vec<u8> = (0..ch as u8).rev().collect();
        let delta: Vec<i16> = (0..frames * ch)
            .map(|i| (i as i16).wrapping_mul(29047))
            .collect();
        let models: Vec<_> = (0..ch)
            .map(|c| if c == 0 { vec![] } else { vec![(c - 1, -85)] })
            .collect();
        let (mut payload, planes) = residuals(&delta, &models, &order);
        payload.extend(super::rice::encode(&planes, frames));
        let mut expected = vec![0; 2 * delta.len()];
        for (c, row) in delta.chunks_exact(frames).enumerate() {
            let mut last = 0i16;
            for (i, &v) in row.iter().enumerate() {
                last = last.wrapping_add(v);
                let offset = (i * ch + order[c] as usize) * 2;
                expected[offset..offset + 2].copy_from_slice(&last.to_le_bytes());
            }
        }
        assert_eq!(
            restore(&payload, expected.len(), ch, vec![], 23).unwrap(),
            expected
        );
        payload.pop();
        assert!(restore(&payload, expected.len(), ch, vec![], 23).is_err());
    }
}
