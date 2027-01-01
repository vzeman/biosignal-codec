//! Byte-renormalized range ANS. Separate block-adaptive low/high byte models.
use super::bad;
use std::io;

const SCALE: u32 = 4096;
const L: u32 = 1 << 23;

fn encode_bytes(src: &[u8], out: &mut Vec<u8>) {
    let mut counts = [0u32; 256];
    for &b in src {
        counts[b as usize] += 1;
    }
    let used = counts.iter().filter(|&&n| n > 0).count() as u32;
    out.push((used - 1) as u8);
    if used == 1 {
        out.push(src[0]);
        return;
    }
    // Reserve one slot per observed symbol, then distribute the rest
    // proportional to the cumulative count without rounding drift.
    let mut start = [0u32; 256];
    let mut total = 0;
    let mut seen = 0u64;
    let mut allocated = 0;
    for (b, n) in counts.iter_mut().enumerate() {
        if *n == 0 {
            continue;
        }
        seen += u64::from(*n);
        let target = (seen * u64::from(SCALE - used) / src.len() as u64) as u32;
        *n = 1 + target - allocated;
        allocated = target;
        start[b] = total;
        total += *n;
        out.push(b as u8);
        out.extend((*n as u16).to_le_bytes());
    }
    write_state(src, out, &counts, &start);
}
fn write_state(src: &[u8], out: &mut Vec<u8>, counts: &[u32; 256], start: &[u32; 256]) {
    let from = out.len();
    let mut state = L;
    for &v in src.iter().rev() {
        let b = v as usize;
        let f = counts[b];
        while state >= (L / SCALE * 256) * f {
            out.push(state as u8);
            state >>= 8;
        }
        state = (state / f) * SCALE + state % f + start[b];
    }
    out.extend(state.to_be_bytes());
    out[from..].reverse();
}

fn decode_bytes(src: &mut &[u8], out: &mut [u8]) -> io::Result<()> {
    let used = usize::from(src.first().copied().ok_or_else(bad)?) + 1;
    *src = &src[1..];
    if used == 1 {
        out.fill(*src.first().ok_or_else(bad)?);
        *src = &src[1..];
        return Ok(());
    }
    let mut table = [(0u8, 0u16, 0u16); SCALE as usize];
    let mut total = 0;
    let mut last = None;
    for _ in 0..used {
        let entry = src.get(..3).ok_or_else(bad)?;
        let b = entry[0];
        let f = u16::from_le_bytes([entry[1], entry[2]]);
        if last.is_some_and(|x| b <= x) || f == 0 {
            return Err(bad());
        }
        last = Some(b);
        let end = total + usize::from(f);
        table
            .get_mut(total..end)
            .ok_or_else(bad)?
            .fill((b, f, total as u16));
        total = end;
        *src = &src[3..];
    }
    if total != SCALE as usize {
        return Err(bad());
    }
    let mut state = u32::from_le_bytes(src.get(..4).ok_or_else(bad)?.try_into().unwrap());
    if !(L..L * 256).contains(&state) {
        return Err(bad());
    }
    *src = &src[4..];
    for v in out {
        let slot = state % SCALE;
        let (b, f, start) = table[slot as usize];
        *v = b;
        state = u32::from(f) * (state / SCALE) + slot - u32::from(start);
        while state < L {
            state = (state << 8) | u32::from(*src.first().ok_or_else(bad)?);
            *src = &src[1..];
        }
    }
    if state != L {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn encode(planes: &[u8], frames: usize) -> Vec<u8> {
    let mut out = vec![];
    let mut buf = Vec::with_capacity(planes.len() / 2);
    for b in 0..2 {
        buf.clear();
        for row in planes.chunks_exact(2 * frames) {
            buf.extend_from_slice(&row[b * frames..(b + 1) * frames]);
        }
        encode_bytes(&buf, &mut out);
    }
    out
}

pub(super) fn decode(mut src: &[u8], n: usize, frames: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; n];
    let mut buf = vec![0; n / 2];
    for b in 0..2 {
        decode_bytes(&mut src, &mut buf)?;
        for (row, data) in out
            .chunks_exact_mut(2 * frames)
            .zip(buf.chunks_exact(frames))
        {
            row[b * frames..(b + 1) * frames].copy_from_slice(data);
        }
    }
    if !src.is_empty() {
        return Err(bad());
    }
    Ok(out)
}

#[test]
fn roundtrip() {
    for x in [
        vec![0; 1000],
        (0..65536).map(|i| (i % 256) as u8).collect(),
        (0..10000)
            .map(|i| if i % 17 == 0 { i as u8 } else { 0 })
            .collect(),
    ] {
        let data = encode(&x, x.len() / 2);
        assert_eq!(decode(&data, x.len(), x.len() / 2).unwrap(), x);
        assert!(decode(&data[..data.len() - 1], x.len(), x.len() / 2).is_err());
    }
}

#[test]
fn rejects_malformed_tables_states_and_trailing_bytes() {
    let mut output = [0; 2];
    let mut data = vec![1, 0, 0, 8, 1, 0, 8];
    data.extend(L.to_le_bytes());
    for (pos, value) in [(2, 0), (4, 0), (6, 7), (6, 255), (9, 0), (10, 128)] {
        let mut bad_data = data.clone();
        bad_data[pos] = value;
        if pos == 2 {
            bad_data[3] = 0;
        }
        assert!(decode_bytes(&mut &bad_data[..], &mut output).is_err());
    }
    assert!(decode(&[0, 1, 0, 2, 0], 4, 2).is_err());
}

// A positive count for every byte allows unseen values in future recordings.
#[derive(Clone)]
pub(crate) struct Table {
    freq: [u32; 256],
    start: [u32; 256],
}
impl Table {
    pub(crate) fn train(planes: &[u8], frames: usize, byte: usize) -> Self {
        let mut freq = [0u32; 256];
        for row in planes.chunks_exact(2 * frames) {
            for &b in &row[byte * frames..(byte + 1) * frames] {
                freq[b as usize] += 1;
            }
        }
        let mut seen = 0u64;
        let mut allocated = 0;
        for f in &mut freq {
            seen += u64::from(*f);
            let target = (seen * u64::from(SCALE - 256) / (planes.len() / 2) as u64) as u32;
            *f = 1 + target - allocated;
            allocated = target;
        }
        Self::new(freq).unwrap()
    }
    fn new(freq: [u32; 256]) -> io::Result<Self> {
        let mut start = [0; 256];
        let mut sum = 0;
        for (s, &f) in start.iter_mut().zip(&freq) {
            if f == 0 || f > SCALE {
                return Err(bad());
            }
            *s = sum;
            sum += f;
        }
        if sum != SCALE {
            return Err(bad());
        }
        Ok(Self { freq, start })
    }
    pub(crate) fn read(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != 512 {
            return Err(bad());
        }
        Self::new(std::array::from_fn(|i| {
            u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]) as u32
        }))
    }
    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        for &f in &self.freq {
            out.extend((f as u16).to_le_bytes());
        }
    }
    pub(crate) fn header(&self, out: &mut Vec<u8>) {
        out.push(255);
        for (b, &f) in self.freq.iter().enumerate() {
            out.push(b as u8);
            out.extend((f as u16).to_le_bytes());
        }
    }
    pub(crate) fn encode(&self, src: &[u8], out: &mut Vec<u8>) {
        write_state(src, out, &self.freq, &self.start);
    }
}
