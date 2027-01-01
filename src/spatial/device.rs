//! Only the encoder carries state. Every decoded block is independent.
use super::{channel_planes, predict, Compressor, Term, LIMIT};
use std::io;

#[derive(Default)]
pub(crate) struct Encoder<'a> {
    upload: bool,
    trained: Option<&'a super::trained::Model>,
    models: Vec<Vec<Term>>,
    gram: Vec<i64>,
    payload: Vec<u8>,
    symbols: Vec<u8>,
    residual: Vec<i16>,
    age: usize,
    baseline: usize,
    delta: Vec<i16>,
    planes: Vec<u8>,
    acc: Vec<i32>,
}

impl<'m> Encoder<'m> {
    pub(crate) fn install(&mut self, model: &'m super::trained::Model, upload: bool) {
        self.upload = upload;
        self.trained = Some(model);
    }
    pub(crate) fn encode<'a>(
        &'a mut self,
        raw: &'a [u8],
        ch: usize,
        ctx: Option<&'a mut Compressor>,
    ) -> io::Result<(u8, &'a [u8])> {
        if !raw.len().is_multiple_of(2 * ch) || raw.len() <= 4 * ch {
            return Ok((0, raw));
        }
        let frames = raw.len() / (2 * ch);
        self.delta.resize(raw.len() / 2, 0);
        for (c, row) in self.delta.chunks_exact_mut(frames).enumerate() {
            let c = self.trained.map_or(c, |m| m.order[c]);
            let mut last = 0i16;
            for (d, f) in row.iter_mut().zip(raw.chunks_exact(2 * ch)) {
                let v = i16::from_le_bytes([f[2 * c], f[2 * c + 1]]);
                *d = v.wrapping_sub(last);
                last = v;
            }
        }
        if self.trained.is_none() && self.age == 0 {
            self.gram.resize(ch * ch, 0);
            self.models.resize_with(ch, || Vec::with_capacity(LIMIT));
            calibrate(&self.delta, frames, &mut self.gram, &mut self.models);
        }
        let tag = self
            .trained
            .map_or(if ctx.is_none() { 23 } else { 7 }, |m| m.tag);
        let rice = tag == 23;
        let data = &mut self.payload;
        data.clear();
        // Leave space for metadata and one last Rice row before the raw
        // fallback check. Mean-based k bounds average quotient to <= 2.
        if tag != 24 || !self.upload {
            data.reserve(raw.len() + 10 * ch + 3 * frames + 3);
        }
        let mut omitted = 0;
        if let Some(model) = self.trained {
            if self.upload {
                omitted = model.prefix.len();
            } else {
                data.extend_from_slice(&model.prefix);
            }
        } else {
            if rice {
                data.extend(0..ch as u8);
            }
            for terms in &self.models {
                data.push(terms.len() as u8);
                for &(j, q) in terms {
                    data.extend([j as u8, q as u8]);
                }
            }
        }
        self.acc.resize(frames, 0);
        let books = self.trained.map_or(&[][..], |m| m.books.as_slice());
        if books.is_empty() {
            self.planes
                .resize(if rice { 2 * frames } else { raw.len() }, 0);
        } else {
            self.residual.resize(frames, 0);
        }
        let models = self.trained.map_or(&self.models, |m| &m.models);
        for (c, terms) in models.iter().enumerate() {
            predict(&self.delta, terms, &mut self.acc);
            if let Some(book) = books.get(c) {
                for ((v, &d), &a) in self
                    .residual
                    .iter_mut()
                    .zip(&self.delta[c * frames..])
                    .zip(&self.acc)
                {
                    *v = d.wrapping_sub((a >> 6) as i16);
                }
                book.encode(&mut self.residual, data);
                if data.len() + omitted >= raw.len() {
                    return Ok((0, raw));
                }
                continue;
            }
            if matches!(tag, 24 | 27) {
                let (low, high) = self.planes.split_at_mut(ch * frames);
                let range = c * frames..(c + 1) * frames;
                grouped(
                    &self.delta[range.clone()],
                    &self.acc,
                    &mut low[range.clone()],
                    &mut high[range],
                );
                continue;
            }
            let start = if rice { 0 } else { 2 * c * frames };
            let row = &mut self.planes[start..start + 2 * frames];
            channel_planes(&self.delta[c * frames..(c + 1) * frames], &self.acc, row);
            if rice {
                if self.trained.is_some() {
                    crate::rice::adaptive_row(data, row);
                } else {
                    crate::rice::stream_row(data, row);
                }
                if data.len() >= raw.len() {
                    break;
                }
            }
        }
        if let Some(ctx) = ctx {
            if tag == 27 {
                let winner = super::archive::choose(&self.planes, frames, ctx, data)?;
                return if data.len() + omitted < raw.len() {
                    Ok((winner, data))
                } else {
                    Ok((0, raw))
                };
            }
            let compressed = ctx.compress(&self.planes)?;
            // Shared uploads can borrow the compressor buffer until the next block.
            if tag == 24 && self.upload {
                return if compressed.len() + omitted < raw.len() {
                    Ok((tag, compressed))
                } else {
                    Ok((0, raw))
                };
            }
            data.extend_from_slice(compressed);
        }
        if let Some(model) = self.trained {
            if let Some(tables) = &model.tables {
                if self.upload {
                    data.extend([0; 4]);
                    omitted += 2 * 769 - 4;
                }
                for (b, t) in tables.iter().enumerate() {
                    if !self.upload {
                        t.header(data);
                    }
                    self.symbols.clear();
                    for row in self.planes.chunks_exact(2 * frames) {
                        self.symbols
                            .extend_from_slice(&row[b * frames..(b + 1) * frames]);
                    }
                    t.encode(&self.symbols, data);
                    if self.upload && b == 0 {
                        let len = (data.len() - 4) as u32;
                        data[..4].copy_from_slice(&len.to_le_bytes());
                    }
                }
            }
        } else {
            // Refresh on the next block if bytes/sample rise by more than 12.5%.
            // Compare fixed-point rates so short final blocks are safe on 32-bit.
            let rate = data.len().min(raw.len()) * 1024 / raw.len();
            if self.age == 0 {
                self.baseline = rate;
            }
            self.age = if rate * 8 > self.baseline * 9 {
                0
            } else {
                (self.age + 1) % 16
            };
        }
        if data.len() + omitted >= raw.len() {
            Ok((0, raw))
        } else {
            Ok((tag, data))
        }
    }
}

// Write directly into the two contiguous planes, with no transpose pass.
fn grouped(row: &[i16], acc: &[i32], lo: &mut [u8], hi: &mut [u8]) {
    let mut i = 0;
    #[cfg(all(
        target_arch = "aarch64",
        target_feature = "neon",
        not(feature = "portable")
    ))]
    {
        use std::arch::aarch64::*;
        let n = row.len().min(acc.len()).min(lo.len()).min(hi.len());
        while i + 8 <= n {
            // SAFETY: NEON is enabled and each slice has eight lanes remaining.
            unsafe {
                let a = vshrn_n_s32::<6>(vld1q_s32(acc[i..].as_ptr()));
                let b = vshrn_n_s32::<6>(vld1q_s32(acc[i + 4..].as_ptr()));
                let d = vsubq_s16(vld1q_s16(row[i..].as_ptr()), vcombine_s16(a, b));
                let z = vreinterpretq_u16_s16(veorq_s16(vshlq_n_s16::<1>(d), vshrq_n_s16::<15>(d)));
                vst1_u8(lo[i..].as_mut_ptr(), vmovn_u16(z));
                vst1_u8(hi[i..].as_mut_ptr(), vshrn_n_u16::<8>(z));
            }
            i += 8;
        }
    }
    while i < row.len() {
        let d = row[i].wrapping_sub((acc[i] >> 6) as i16);
        [lo[i], hi[i]] = ((d << 1) ^ (d >> 15)).to_le_bytes();
        i += 1;
    }
}

// Use at most 512 deltas per channel, excluding the initial absolute sample.
// Each Gram entry is bounded by 2^39. Q6 weights, four terms and the
// squared-error gain calculation below all fit comfortably in signed i64.
fn calibrate(delta: &[i16], frames: usize, gram: &mut [i64], models: &mut [Vec<Term>]) {
    let ch = delta.len() / frames;
    let step = (frames - 1).div_ceil(512);

    for (c, row) in delta.chunks_exact(frames).enumerate() {
        for (j, other) in delta.chunks_exact(frames).take(c + 1).enumerate() {
            let dot = (1..frames)
                .step_by(step)
                .map(|i| i64::from(row[i]) * i64::from(other[i]))
                .sum::<i64>();
            gram[c * ch + j] = dot;
            gram[j * ch + c] = dot;
        }
        let terms = &mut models[c];
        terms.clear();
        let weight = |j: usize, terms: &[Term]| {
            let var = gram[j * ch + j].max(1);
            let cov = 64 * gram[c * ch + j]
                - terms
                    .iter()
                    .filter(|&&(k, _)| k != j)
                    .map(|&(k, q)| i64::from(q) * gram[k * ch + j])
                    .sum::<i64>();
            let q = ((cov + cov.signum() * (var / 2)) / var).clamp(-128, 127);
            (q * (2 * cov - q * var), q as i32)
        };
        for _ in 0..LIMIT.min(c) {
            let mut best = gram[c * ch + c] * 4;
            let mut term = None;
            for j in 0..c {
                if terms.iter().any(|&(k, _)| k == j) {
                    continue;
                }
                let (gain, q) = weight(j, terms);
                if gain > best {
                    best = gain;
                    term = Some((j, q));
                }
            }
            let Some(t) = term else { break };
            terms.push(t);
            for k in 0..terms.len() - 1 {
                terms[k].1 = weight(terms[k].0, terms).1;
            }
        }
        terms.retain(|&(_, q)| q != 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periodic_and_early_refresh() {
        let mut encoder = Encoder::default();
        let quiet = vec![0; 8192];
        for i in 1..=17 {
            let (tag, _) = encoder.encode(&quiet, 8, None).unwrap();
            assert_eq!(tag, 23);
            assert_eq!(encoder.age, i % 16);
        }
        let noisy: Vec<_> = (0..8192).map(|i| (i * 37 + i / 11) as u8).collect();
        encoder.encode(&noisy, 8, None).unwrap();
        assert_eq!(encoder.age, 0);
        encoder.encode(&quiet, 8, None).unwrap();
        assert_eq!(encoder.age, 1);
    }
}

#[test]
fn grouped_matches_channel_planes_for_every_tail() {
    let row: Vec<_> = (0..265).map(|i| (i as i16).wrapping_mul(18763)).collect();
    let acc: Vec<_> = (0..265)
        .map(|i| (i * 117373) % 30000000 - 15000000)
        .collect();
    for n in 0..=row.len() {
        let mut expected = vec![0; 2 * n];
        channel_planes(&row[..n], &acc[..n], &mut expected);
        let mut actual = vec![0; 2 * n];
        let (lo, hi) = actual.split_at_mut(n);
        grouped(&row[..n], &acc[..n], lo, hi);
        assert_eq!(expected, actual);
    }
}
