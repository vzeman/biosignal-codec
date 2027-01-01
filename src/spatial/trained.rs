//! Offline fitting for interleaved little-endian i16 recordings.
use crate::{bad, layout, rans::Table, size, trailer, write_blocks, Profile, BLOCK};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Natural,
    Ordered,
    /// Offline order selection for grouped residual planes at 64 KiB.
    Eco,
    /// Offline Eco plus a per-block temporal order search, default 1 MiB.
    Archive,
    Rice,
    Ans,
    /// Channel-specific canonical prefix codes.
    Table,
    /// Add a trained second-order temporal predictor to Table.
    TableAr,
}

/// A validated, channel-layout-specific predictor. Never required for BPX1 decoding.
pub struct Model {
    pub(crate) tag: u8,
    pub(crate) prefix: Vec<u8>,
    pub(super) order: Vec<usize>,
    pub(super) models: Vec<Vec<super::Term>>,
    pub(super) books: Vec<super::huffman::Book>,
    pub(super) tables: Option<[Table; 2]>,
}

impl Model {
    /// Train on one contiguous segment, up to 16 MiB. Keep montage and units fixed.
    pub fn train(raw: &[u8], ch: usize, mode: Mode) -> io::Result<Self> {
        if matches!(mode, Mode::Archive) {
            return Self::train_archive(raw, ch, BLOCK);
        }
        Self::fit(raw, ch, mode, 65536)
    }
    /// Choose an electrode order by comparing complete uploads at the target cap.
    pub fn train_eco(raw: &[u8], ch: usize, cap: usize) -> io::Result<Self> {
        Self::fit(raw, ch, Mode::Eco, cap)
    }
    /// Reuse an Eco calibration without repeating the spatial search.
    pub fn into_archive(mut self) -> io::Result<Self> {
        if self.tag != 24 {
            return Err(bad());
        }
        self.tag = 27;
        Ok(self)
    }
    pub fn train_archive(raw: &[u8], ch: usize, cap: usize) -> io::Result<Self> {
        Self::train_eco(raw, ch, cap)?.into_archive()
    }
    fn fit(raw: &[u8], ch: usize, mode: Mode, cap: usize) -> io::Result<Self> {
        let stride = layout(2, ch)?;
        if raw.len() > 16 * BLOCK || !raw.len().is_multiple_of(stride) || raw.len() < stride * 2 {
            return Err(bad());
        }
        let frames = raw.len() / stride;
        let mut delta = vec![0i16; raw.len() / 2];
        let mut gram = vec![vec![0.; ch]; ch];
        for c in 0..ch {
            let mut last = 0i16;
            for (d, f) in delta[c * frames..].iter_mut().zip(raw.chunks_exact(stride)) {
                let v = i16::from_le_bytes([f[2 * c], f[2 * c + 1]]);
                *d = v.wrapping_sub(last);
                last = v;
            }
            let row = &delta[c * frames..(c + 1) * frames];
            for (j, other) in delta.chunks_exact(frames).take(c + 1).enumerate() {
                let dot = row
                    .iter()
                    .zip(other)
                    .skip(1)
                    .map(|(&x, &y)| i64::from(x) * i64::from(y))
                    .sum::<i64>() as f64;
                gram[c][j] = dot;
                gram[j][c] = dot;
            }
            gram[c][c] = gram[c][c] * 1.00001 + 1.;
        }
        let tag = match mode {
            Mode::Natural => 7,
            Mode::Ordered => 8,
            Mode::Eco | Mode::Archive => 24,
            Mode::Rice => 23,
            Mode::Ans => 15,
            Mode::Table => 25,
            Mode::TableAr => 26,
        };
        let ordered = matches!(tag, 8 | 23..=26);
        let order: Vec<_> = if ordered {
            super::order(&gram)
        } else {
            (0..ch).collect()
        };
        let build = |order: Vec<usize>| {
            let matrix: Vec<Vec<_>> = order
                .iter()
                .map(|&i| order.iter().map(|&j| gram[i][j]).collect())
                .collect();
            let models: Vec<_> = (0..ch).map(|c| super::fit(&matrix, c)).collect();
            let mut prefix = vec![];
            if ordered {
                prefix.extend(order.iter().map(|&i| i as u8));
            }
            for terms in &models {
                prefix.push(terms.len() as u8);
                for &(j, q) in terms {
                    prefix.extend([j as u8, q as u8]);
                }
            }
            Self {
                tag,
                prefix,
                order,
                models,
                tables: None,
                books: vec![],
            }
        };
        let mut model = build(order);
        if tag == 24 {
            // No search or floating-point fitting runs on the recorder.
            struct Count(usize);
            impl Write for Count {
                fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                    self.0 += buf.len();
                    Ok(buf.len())
                }
                fn flush(&mut self) -> io::Result<()> {
                    Ok(())
                }
            }
            let score = |candidate: &Self| -> io::Result<usize> {
                let mut stream = Count(0);
                candidate.encode(raw, &mut stream, cap, true)?;
                Ok(stream.0)
            };
            let mut best = score(&model)?;
            let mut energy: Vec<_> = (0..ch).collect();
            energy.sort_by(|&a, &b| gram[a][a].total_cmp(&gram[b][b]));
            let reverse = model.order.iter().rev().copied().collect();
            for perm in [(0..ch).collect(), reverse, energy] {
                let candidate = build(perm);
                let bytes = score(&candidate)?;
                if bytes < best {
                    model = candidate;
                    best = bytes;
                }
            }
        }
        if matches!(tag, 25 | 26) {
            let mut ordered_delta = Vec::with_capacity(delta.len());
            for &j in &model.order {
                ordered_delta.extend_from_slice(&delta[j * frames..(j + 1) * frames]);
            }
            let mut acc = vec![0; frames];
            let mut row = vec![0i16; frames];
            for (terms, values) in model.models.iter().zip(ordered_delta.chunks_exact(frames)) {
                super::predict(&ordered_delta, terms, &mut acc);
                for ((v, &x), &a) in row.iter_mut().zip(values).zip(&acc) {
                    *v = x.wrapping_sub((a >> 6) as i16);
                }
                let book = super::huffman::Book::train(&mut row, tag == 26);
                book.save(&mut model.prefix, tag == 26);
                model.books.push(book);
            }
        }
        if tag == 15 {
            let (_, planes) = super::residuals(&delta, &model.models, &[]);
            model.tables = Some(std::array::from_fn(|b| Table::train(&planes, frames, b)));
        }
        Ok(model)
    }
    pub fn channels(&self) -> usize {
        self.models.len()
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = b"BTM1".to_vec();
        v.extend([self.channels() as u8, self.tag]);
        v.extend((self.prefix.len() as u16).to_le_bytes());
        v.extend(&self.prefix);
        if let Some(tables) = &self.tables {
            for t in tables {
                t.save(&mut v);
            }
        }
        v.extend(Sha256::digest(&v));
        v
    }
    fn read(input: &mut impl Read) -> io::Result<Self> {
        let mut h = [0; 8];
        input.read_exact(&mut h)?;
        let ch = h[4] as usize;
        let tag = h[5];
        let len = u16::from_le_bytes([h[6], h[7]]) as usize;
        if &h[..4] != b"BTM1" || ch == 0 || !matches!(tag, 7 | 8 | 15 | 23..=27) || len > ch * 29 {
            return Err(bad());
        }
        let mut prefix = vec![0; len];
        input.read_exact(&mut prefix)?;
        let (perm, terms, rest) = super::parse_model(&prefix, ch, tag)?;
        let books = if matches!(tag, 25 | 26) {
            super::huffman::Book::parse(rest, ch, tag == 26)?
        } else if rest.is_empty() {
            vec![]
        } else {
            return Err(bad());
        };
        let order = (0..ch).map(|i| perm.map_or(i, |p| p[i] as usize)).collect();
        let models = terms
            .into_iter()
            .map(|(n, row)| row[..n].to_vec())
            .collect();
        let tables = if tag == 15 {
            let mut buf = [0; 1024];
            input.read_exact(&mut buf)?;
            Some([Table::read(&buf[..512])?, Table::read(&buf[512..])?])
        } else {
            None
        };
        let model = Self {
            tag,
            prefix,
            order,
            models,
            tables,
            books,
        };
        let mut hash = [0; 32];
        input.read_exact(&mut hash)?;
        if !model.to_bytes().ends_with(&hash) {
            return Err(bad());
        }
        Ok(model)
    }
    pub fn from_bytes(mut bytes: &[u8]) -> io::Result<Self> {
        let m = Self::read(&mut bytes)?;
        if !bytes.is_empty() {
            return Err(bad());
        }
        Ok(m)
    }
    /// Emit independent BPX1 blocks, or BPT1 for a transport with a shared header.
    pub fn encode(
        &self,
        input: impl Read,
        out: impl Write,
        cap: usize,
        upload: bool,
    ) -> io::Result<()> {
        write_blocks(
            input,
            out,
            2,
            self.channels(),
            cap,
            Profile::Trained(self, upload),
            false,
        )
    }
}

/// Expand a shared-header upload into ordinary BPX1 while verifying the waveform.
pub fn expand(mut input: impl Read, mut out: impl Write) -> io::Result<()> {
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    if &magic != b"BPT1" {
        return Err(bad());
    }
    restore_upload(input, &mut out, true)
}
pub(crate) fn restore_upload(
    mut input: impl Read,
    out: &mut impl Write,
    expand: bool,
) -> io::Result<()> {
    let model = Model::read(&mut input)?;
    let ch = model.channels();
    if expand {
        out.write_all(b"BPX1")?;
        out.write_all(&[2, ch as u8])?;
    }
    let mut hash = Sha256::new();
    loop {
        let n = size(&mut input)?;
        if n == 0 {
            break;
        }
        let m = size(&mut input)?;
        let mut tag = [0];
        input.read_exact(&mut tag)?;
        if n > BLOCK
            || m == 0
            || m > n
            || !(tag[0] == model.tag || (model.tag == 27 && tag[0] == 24) || tag[0] == 0 && m == n)
        {
            return Err(bad());
        }
        let mut data = if tag[0] == 0 {
            vec![]
        } else {
            model.prefix.clone()
        };
        let offset = data.len();
        if offset + m > n {
            return Err(bad());
        }
        if tag[0] == 15 {
            if m < 12 || offset + m + 2 * 769 - 4 > n {
                return Err(bad());
            }
            let low = size(&mut input)?;
            if !(4..=m - 8).contains(&low) {
                return Err(bad());
            }
            let tables = model.tables.as_ref().ok_or_else(bad)?;
            for (table, len) in tables.iter().zip([low, m - 4 - low]) {
                table.header(&mut data);
                let start = data.len();
                data.resize(start + len, 0);
                input.read_exact(&mut data[start..])?;
            }
        } else {
            data.resize(offset + m, 0);
            input.read_exact(&mut data[offset..])?;
        }
        let decoded;
        let raw = if tag[0] == 0 {
            &data
        } else {
            decoded = super::restore_cached(&data, n, ch, vec![], tag[0], Some(&model.books))?;
            &decoded
        };
        hash.update(raw);
        if expand {
            out.write_all(&(n as u32).to_le_bytes())?;
            out.write_all(&(data.len() as u32).to_le_bytes())?;
            out.write_all(&tag)?;
            out.write_all(&data)?;
        } else {
            out.write_all(raw)?;
        }
    }
    let digest = trailer(&mut input, hash)?;
    if expand {
        out.write_all(&[0; 4])?;
        out.write_all(&digest)?;
    }
    out.flush()
}
