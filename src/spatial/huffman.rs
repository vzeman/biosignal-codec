//! Channel-specific canonical prefix codes. The 8-bit limit permits one
//! lookup per decoded symbol and packing four common codes into one u32.
use crate::bad;
use std::{cmp::Reverse, collections::BinaryHeap, io};

type Lookup = [(u8, u8); 256];
pub(super) struct Book {
    lookup: std::sync::OnceLock<Box<Lookup>>,
    bits: [u8; 32],
    len: [u8; 32],
    shift: u8,
    ar: [i8; 2],
}

fn lengths(counts: [u32; 32]) -> [u8; 32] {
    // Raise the pseudocount until even rare symbols have bounded depth.
    let mut floor = 1;
    loop {
        let mut heap: BinaryHeap<_> = counts
            .iter()
            .enumerate()
            .map(|(i, &n)| Reverse((n.max(floor), 1u32 << i)))
            .collect();
        let mut len = [0; 32];
        while heap.len() > 1 {
            let Reverse((a, x)) = heap.pop().unwrap();
            let Reverse((b, y)) = heap.pop().unwrap();
            for (i, v) in len.iter_mut().enumerate() {
                if (x | y) & (1 << i) != 0 {
                    *v += 1;
                }
            }
            heap.push(Reverse((a + b, x | y)));
        }
        if len.iter().all(|&l| l <= 8) {
            return len;
        }
        floor *= 2;
    }
}

impl Book {
    fn new(len: [u8; 32], shift: u8, ar: [i8; 2]) -> io::Result<Self> {
        if shift > 11 || len.iter().any(|&v| !(1..=8).contains(&v)) {
            return Err(bad());
        }
        let mut bits = [0; 32];
        let mut next = 0u16;
        for l in 1..=8 {
            for (i, &n) in len.iter().enumerate() {
                if n == l {
                    bits[i] = (next as u8).reverse_bits();
                    next += 1 << (8 - l);
                }
            }
        }
        if next != 256 {
            return Err(bad());
        }
        Ok(Self {
            lookup: Default::default(),
            bits,
            len,
            shift,
            ar,
        })
    }
    pub(super) fn train(row: &mut [i16], temporal: bool) -> Self {
        let ar = if temporal {
            crate::temporal::fit(&row[1..])
        } else {
            [0; 2]
        };
        if temporal {
            crate::temporal::ar(&mut row[1..], ar, false);
        }
        let mut best = None;
        let mut cost = u64::MAX;
        for shift in 0..=11 {
            let mut counts = [0u32; 32];
            for &v in &row[1..] {
                counts[((zig(v) >> shift) as usize).min(31)] += 1;
            }
            let len = lengths(counts);
            let size = counts
                .iter()
                .zip(len)
                .enumerate()
                .map(|(i, (&n, l))| u64::from(n) * u64::from(l + if i == 31 { 16 } else { shift }))
                .sum();
            if size < cost {
                best = Some(Self::new(len, shift, ar).unwrap());
                cost = size;
            }
            if counts[31] == 0 && shift >= 2 {
                break;
            }
        }
        best.unwrap()
    }
    pub(super) fn save(&self, out: &mut Vec<u8>, temporal: bool) {
        out.push(self.shift);
        if temporal {
            out.extend(self.ar.map(|x| x as u8));
        }
        for pair in self.len.chunks_exact(2) {
            out.push(pair[0] | pair[1] << 4);
        }
    }
    pub(super) fn parse(bytes: &[u8], ch: usize, temporal: bool) -> io::Result<Vec<Self>> {
        let width = if temporal { 19 } else { 17 };
        if bytes.len() != width * ch {
            return Err(bad());
        }
        bytes
            .chunks_exact(width)
            .map(|p| {
                let ar = if temporal {
                    [p[1] as i8, p[2] as i8]
                } else {
                    [0; 2]
                };
                let l = &p[width - 16..];
                Self::new(
                    std::array::from_fn(|i| (l[i / 2] >> (4 * (i % 2))) & 15),
                    p[0],
                    ar,
                )
            })
            .collect()
    }
    pub(super) fn encode(&self, row: &mut [i16], out: &mut Vec<u8>) {
        out.extend(row[0].to_le_bytes());
        let row = &mut row[1..];
        if self.ar != [0; 2] {
            crate::temporal::ar(row, self.ar, false);
        }
        for x in row.iter_mut() {
            *x = zig(*x) as i16;
        }
        let mut w = Writer {
            out,
            bits: 0,
            used: 0,
        };
        let mut i = 0;
        #[cfg(all(
            target_arch = "aarch64",
            target_feature = "neon",
            not(feature = "portable"),
            target_endian = "little"
        ))]
        if self.shift <= 8 {
            use std::arch::aarch64::*;
            // SAFETY: tables have two 16-byte halves, each loop loads 16
            // complete samples. No indexed loads beyond a table are issued.
            unsafe {
                let codes = uint8x16x2_t(
                    vld1q_u8(self.bits.as_ptr()),
                    vld1q_u8(self.bits[16..].as_ptr()),
                );
                let widths = uint8x16x2_t(
                    vld1q_u8(self.len.as_ptr()),
                    vld1q_u8(self.len[16..].as_ptr()),
                );
                while i + 16 <= row.len() {
                    let a = vreinterpretq_u16_s16(vld1q_s16(row[i..].as_ptr()));
                    let b = vreinterpretq_u16_s16(vld1q_s16(row[i + 8..].as_ptr()));
                    if vmaxvq_u16(vmaxq_u16(a, b)) >> self.shift >= 31 {
                        for &v in &row[i..i + 16] {
                            self.one(v as u16, &mut w);
                        }
                    } else if self.shift != 0 {
                        // Each code plus remainder fits u16. Combine adjacent
                        // lanes into 32-bit groups before the serial flush.
                        let shift = vdupq_n_s16(-i16::from(self.shift));
                        let idx = vcombine_u8(
                            vmovn_u16(vshlq_u16(a, shift)),
                            vmovn_u16(vshlq_u16(b, shift)),
                        );
                        let base = vqtbl2q_u8(codes, idx);
                        let len = vqtbl2q_u8(widths, idx);
                        let rem = vdupq_n_u16((1 << self.shift) - 1);
                        for (x, c, l) in [
                            (a, vget_low_u8(base), vget_low_u8(len)),
                            (b, vget_high_u8(base), vget_high_u8(len)),
                        ] {
                            let widths = vmovl_u8(l);
                            let full = vorrq_u16(
                                vmovl_u8(c),
                                vshlq_u16(vandq_u16(x, rem), vreinterpretq_s16_u16(widths)),
                            );
                            let lens = vaddq_u16(widths, vdupq_n_u16(u16::from(self.shift)));
                            let p = vreinterpretq_u32_u16(full);
                            let mask = vdupq_n_u32(65535);
                            let pairs = vorrq_u32(
                                vandq_u32(p, mask),
                                vshlq_u32(
                                    vshrq_n_u32::<16>(p),
                                    vreinterpretq_s32_u32(vandq_u32(
                                        vreinterpretq_u32_u16(lens),
                                        mask,
                                    )),
                                ),
                            );
                            let mut v = [0; 4];
                            let mut l = [0; 4];
                            vst1q_u32(v.as_mut_ptr(), pairs);
                            vst1q_u32(l.as_mut_ptr(), vpaddlq_u16(lens));
                            for j in 0..4 {
                                w.push(v[j], l[j]);
                            }
                        }
                    } else {
                        let idx = vcombine_u8(vmovn_u16(a), vmovn_u16(b));
                        let bits = vreinterpretq_u16_u8(vqtbl2q_u8(codes, idx));
                        let len = vqtbl2q_u8(widths, idx);
                        let mask = vdupq_n_u16(255);
                        let pairs = vorrq_u16(
                            vandq_u16(bits, mask),
                            vshlq_u16(
                                vshrq_n_u16::<8>(bits),
                                vreinterpretq_s16_u16(vandq_u16(vreinterpretq_u16_u8(len), mask)),
                            ),
                        );
                        let lens = vpaddlq_u8(len);
                        let mask = vdupq_n_u32(65535);
                        let p = vreinterpretq_u32_u16(pairs);
                        let groups = vorrq_u32(
                            vandq_u32(p, mask),
                            vshlq_u32(
                                vshrq_n_u32::<16>(p),
                                vreinterpretq_s32_u32(vandq_u32(vreinterpretq_u32_u16(lens), mask)),
                            ),
                        );
                        let mut v = [0; 4];
                        let mut l = [0; 4];
                        vst1q_u32(v.as_mut_ptr(), groups);
                        vst1q_u32(l.as_mut_ptr(), vpaddlq_u16(lens));
                        for j in 0..4 {
                            w.push(v[j], l[j]);
                        }
                    }
                    i += 16;
                }
            }
        }
        while i < row.len() {
            self.one(row[i] as u16, &mut w);
            i += 1;
        }
        while w.used > 0 {
            w.out.push(w.bits as u8);
            w.bits >>= 8;
            w.used = w.used.saturating_sub(8);
        }
    }
    #[inline]
    fn one(&self, v: u16, w: &mut Writer) {
        let s = ((v >> self.shift) as usize).min(31);
        let n = self.len[s];
        let k = if s == 31 { 16 } else { self.shift };
        w.push(
            u32::from(self.bits[s]) | ((u32::from(v) & ((1 << k) - 1)) << n),
            u32::from(n + k),
        );
    }
    fn decode(&self, src: &mut &[u8], row: &mut [i16]) -> io::Result<()> {
        let lut = self.lookup.get_or_init(|| {
            let mut lut = Box::new([(0u8, 0u8); 256]);
            for i in 0..32 {
                let n = self.len[i];
                for idx in (self.bits[i] as usize..256).step_by(1 << n) {
                    lut[idx] = (i as u8, n);
                }
            }
            lut
        });
        let bytes = *src;
        row[0] = i16::from_le_bytes(bytes.get(..2).ok_or_else(bad)?.try_into().unwrap());
        let mut cursor = 2;
        let mut bits = 0u64;
        let mut available = 0u32;
        for x in &mut row[1..] {
            // At most eight code bits plus a 16-bit escape literal.
            if available < 24 {
                if let Some(chunk) = bytes.get(cursor..cursor + 4) {
                    bits |= u64::from(u32::from_le_bytes(chunk.try_into().unwrap())) << available;
                    cursor += 4;
                    available += 32;
                } else {
                    while cursor < bytes.len() {
                        bits |= u64::from(bytes[cursor]) << available;
                        available += 8;
                        cursor += 1;
                    }
                }
            }
            let (s, n) = lut[bits as u8 as usize];
            let k = if s == 31 { 16 } else { self.shift };
            let count = u32::from(n + k);
            if available < count {
                return Err(bad());
            }
            let extra = ((bits >> n) & ((1 << k) - 1)) as u16;
            bits >>= count;
            available -= count;
            let v = if s == 31 {
                if extra >> self.shift < 31 {
                    return Err(bad());
                }
                extra
            } else {
                (u16::from(s) << k) | extra
            };
            *x = ((v >> 1) as i16) ^ -((v & 1) as i16);
        }
        if bits & ((1 << (available % 8)) - 1) != 0 {
            return Err(bad());
        }
        *src = &bytes[cursor - (available / 8) as usize..];
        if self.ar != [0; 2] {
            crate::temporal::ar(&mut row[1..], self.ar, true);
        }
        Ok(())
    }
}
fn zig(v: i16) -> u16 {
    ((v << 1) ^ (v >> 15)) as u16
}
struct Writer<'a> {
    out: &'a mut Vec<u8>,
    bits: u64,
    used: u32,
}
impl Writer<'_> {
    #[inline]
    fn push(&mut self, v: u32, n: u32) {
        self.bits |= u64::from(v) << self.used;
        self.used += n;
        if self.used >= 32 {
            self.out.extend((self.bits as u32).to_le_bytes());
            self.bits >>= 32;
            self.used -= 32;
        }
    }
}

pub(super) fn decode(
    src: &[u8],
    ch: usize,
    frames: usize,
    temporal: bool,
    cached: Option<&[Book]>,
) -> io::Result<Vec<i16>> {
    let len = ch * if temporal { 19 } else { 17 };
    let (meta, mut data) = src.split_at_checked(len).ok_or_else(bad)?;
    let owned;
    let books = if let Some(books) = cached {
        books
    } else {
        owned = Book::parse(meta, ch, temporal)?;
        &owned
    };
    let mut delta = vec![0; ch * frames];
    for (book, row) in books.iter().zip(delta.chunks_exact_mut(frames)) {
        book.decode(&mut data, row)?;
    }
    if !data.is_empty() {
        return Err(bad());
    }
    Ok(delta)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pack_matches_scalar_for_all_shifts_and_tails() {
        for shift in 0..=11 {
            let b = Book::new(
                lengths(std::array::from_fn(|i| 1000 / (i as u32 + 1))),
                shift,
                [0; 2],
            )
            .unwrap();
            for n in 1..=67 {
                let orig: Vec<_> = (0..n)
                    .map(|i| {
                        let v = if i == 0 || i == 35 {
                            65535
                        } else {
                            ((i * 991) % (31 << shift)) as u16
                        };
                        ((v >> 1) as i16) ^ -((v & 1) as i16)
                    })
                    .collect();
                let mut out = vec![];
                b.encode(&mut orig.clone(), &mut out);
                let mut expected = orig[0].to_le_bytes().to_vec();
                let mut bit = 16;
                for &x in &orig[1..] {
                    let v = zig(x);
                    let s = ((v >> shift) as usize).min(31);
                    for (bits, k) in [
                        (u16::from(b.bits[s]), b.len[s]),
                        (v, if s == 31 { 16 } else { shift }),
                    ] {
                        for j in 0..k {
                            if bit % 8 == 0 {
                                expected.push(0);
                            }
                            expected[bit / 8] |= (((bits >> j) & 1) as u8) << (bit % 8);
                            bit += 1;
                        }
                    }
                }
                assert_eq!(out, expected);
                let mut decoded = vec![0; n];
                let mut src = out.as_slice();
                b.decode(&mut src, &mut decoded).unwrap();
                assert!(src.is_empty());
                assert_eq!(orig, decoded);
                assert!(b.decode(&mut &out[..out.len() - 1], &mut decoded).is_err());
            }
        }
    }

    #[test]
    fn reject_invalid_codes_escapes_and_padding() {
        for len in [0, 1, 4, 6, 9] {
            assert!(Book::new([len; 32], 0, [0; 2]).is_err());
        }
        assert!(Book::new([5; 32], 12, [0; 2]).is_err());
        let b = Book::new([5; 32], 0, [0; 2]).unwrap();
        for bytes in [&[0, 0, 0x80][..], &[0, 0, 31, 0, 0]] {
            assert!(b.decode(&mut &bytes[..], &mut [0; 2]).is_err());
        }
    }
}
