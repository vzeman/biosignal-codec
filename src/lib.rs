//! BPS1: bounded, lossless, independently coded blocks, with a SHA-256 trailer.
pub mod convert;
pub mod lossy;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
const BLOCK: usize = 1024 * 1024;
#[link(name = "zstd")]
extern "C" {
    fn ZSTD_compress(dst: *mut u8, cap: usize, src: *const u8, len: usize, level: i32) -> usize;
    fn ZSTD_decompress(dst: *mut u8, cap: usize, src: *const u8, len: usize) -> usize;
    fn ZSTD_isError(code: usize) -> u32;
}
fn bad() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid signal stream or layout",
    )
}
fn zstd(src: &[u8], len: usize, compress: bool) -> io::Result<Vec<u8>> {
    let mut out = vec![0; len];
    // SAFETY: disjoint owned destination and borrowed input span the provided lengths.
    let n = unsafe {
        if compress {
            ZSTD_compress(out.as_mut_ptr(), len, src.as_ptr(), src.len(), 3)
        } else {
            ZSTD_decompress(out.as_mut_ptr(), len, src.as_ptr(), src.len())
        }
    };
    // SAFETY: pure error-code query.
    if unsafe { ZSTD_isError(n) } != 0 || n > len || (!compress && n != len) {
        return Err(bad());
    }
    out.truncate(n);
    Ok(out)
}
fn layout(width: usize, channels: usize) -> io::Result<usize> {
    if !(1..=8).contains(&width) || !(1..=255).contains(&channels) {
        return Err(bad());
    }
    Ok(width * channels)
}
// Wrap deltas at the stored word width, then separate channels and byte planes.
// A partial final frame passes through unchanged, including container padding.
fn transform(src: &[u8], w: usize, ch: usize, reverse: bool) -> Vec<u8> {
    let stride = w * ch;
    let frames = src.len() / stride;
    let mut out = src.to_vec();
    let shift = 64 - 8 * w;
    for c in 0..ch {
        let mut prev = 0u64;
        for i in 0..frames {
            let start = i * stride + c * w;
            let plane = c * w * frames + i;
            let mut word = 0u64;
            for b in 0..w {
                word |= (src[if reverse {
                    plane + b * frames
                } else {
                    start + b
                }] as u64)
                    << (8 * b)
            }
            let code = if reverse {
                let diff = (word >> 1) ^ 0u64.wrapping_sub(word & 1);
                prev = prev.wrapping_add(diff);
                prev
            } else {
                let d = ((word.wrapping_sub(prev) << shift) as i64) >> shift;
                prev = word;
                ((d << 1) ^ (d >> 63)) as u64
            };
            for b in 0..w {
                out[if reverse {
                    start + b
                } else {
                    plane + b * frames
                }] = (code >> (8 * b)) as u8
            }
        }
    }
    out
}
fn best(raw: &[u8], w: usize, ch: usize) -> io::Result<(u8, Vec<u8>)> {
    let n = raw.len();
    let plain = zstd(raw, n + 65536, true)?;
    let delta = zstd(&transform(raw, w, ch, false), n + 65536, true)?;
    let (tag, data) = [(0u8, raw), (1, &plain[..]), (2, &delta[..])]
        .into_iter()
        .min_by_key(|x| x.1.len())
        .unwrap();
    Ok((tag, data.to_vec()))
}
/// Write a BPS1 stream. Width is bytes per word (1–8), channels is the
/// interleaved channel count (1–255). Use (1, 1) for unstructured bytes.
pub fn encode(mut input: impl Read, mut out: impl Write, w: usize, ch: usize) -> io::Result<()> {
    let stride = layout(w, ch)?;
    let mut buf = vec![0; BLOCK / stride * stride];
    out.write_all(b"BPS1")?;
    out.write_all(&[w as u8, ch as u8])?;
    let mut hash = Sha256::new();
    loop {
        let mut n = 0;
        while n < buf.len() {
            match input.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if n == 0 {
            break;
        }
        let raw = &buf[..n];
        hash.update(raw);
        let (tag, data) = best(raw, w, ch)?;
        out.write_all(&(n as u32).to_le_bytes())?;
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(&[tag])?;
        out.write_all(&data)?;
    }
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&hash.finalize())?;
    out.flush()
}
fn size(input: &mut impl Read) -> io::Result<usize> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b) as usize)
}
fn header(input: &mut impl Read) -> io::Result<(usize, usize)> {
    let mut header = [0; 6];
    input.read_exact(&mut header)?;
    if &header[..4] != b"BPS1" {
        return Err(bad());
    }
    let (w, ch) = (header[4] as usize, header[5] as usize);
    layout(w, ch)?;
    Ok((w, ch))
}
fn block(
    mut input: &mut impl Read,
    w: usize,
    ch: usize,
    lossy: bool,
) -> io::Result<Option<Vec<u8>>> {
    let n = size(&mut input)?;
    if n == 0 {
        return Ok(None);
    }
    let m = size(&mut input)?;
    if (lossy && w == 2 && !n.is_multiple_of(w * ch)) || m == 0 || m > n || n > BLOCK {
        return Err(bad());
    }
    let mut tag = [0];
    input.read_exact(&mut tag)?;
    let mut buf = vec![0; m];
    input.read_exact(&mut buf)?;
    let raw = match tag[0] {
        0 if m == n => buf,
        1 => zstd(&buf, n, false)?,
        2 => transform(&zstd(&buf, n, false)?, w, ch, true),
        3 if lossy && w == 2 => lossy::restore(&buf, n, ch)?,
        _ => return Err(bad()),
    };
    Ok(Some(raw))
}
fn trailer(input: &mut impl Read, hash: Sha256) -> io::Result<[u8; 32]> {
    let mut expected = [0; 32];
    input.read_exact(&mut expected)?;
    if hash.finalize()[..] != expected || input.read(&mut [0])? != 0 {
        return Err(bad());
    }
    Ok(expected)
}
fn detect(mut input: impl Read) -> io::Result<((usize, usize), Option<u16>)> {
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    let mut full = magic.as_slice().chain(input);
    match &magic {
        b"BPS1" => Ok((header(&mut full)?, None)),
        b"BPL1" | b"BPF1" => {
            let (ch, bp) = lossy::typed_header(&mut full, &magic)?;
            Ok(((if &magic == b"BPL1" { 2 } else { 4 }, ch), Some(bp)))
        }
        _ => Err(bad()),
    }
}
/// Detect the format automatically. The checksum covers decoded bytes.
/// Discard all output on error.
pub fn decode(mut input: impl Read, mut out: impl Write) -> io::Result<()> {
    let ((w, ch), loss) = detect(&mut input)?;
    restore_stream(input, &mut out, w, ch, loss.is_some())
}
/// Require lossless BPS1.
pub fn decode_lossless(mut input: impl Read, out: impl Write) -> io::Result<()> {
    let (w, ch) = header(&mut input)?;
    restore_stream(input, out, w, ch, false)
}
fn restore_stream(
    mut input: impl Read,
    mut out: impl Write,
    w: usize,
    ch: usize,
    lossy: bool,
) -> io::Result<()> {
    let mut hash = Sha256::new();
    while let Some(raw) = block(&mut input, w, ch, lossy)? {
        hash.update(&raw);
        out.write_all(&raw)?;
    }
    trailer(&mut input, hash)?;
    out.flush()
}
use std::io::{Seek, SeekFrom};
struct Entry {
    offset: u64,
    start: u64,
    digest: [u8; 32],
}
/// Verified in-memory byte index with a one-block cache. Open once per recording.
pub struct Indexed<R> {
    source: R,
    entries: Vec<Entry>,
    size: u64,
    hash: [u8; 32],
    layout: (usize, usize),
    loss: Option<u16>,
    cache: Option<(usize, Vec<u8>)>,
}
impl<R: Read + Seek> Indexed<R> {
    /// Scan and verify the whole stream once, without extracting a temporary file.
    pub fn open(source: R) -> io::Result<Self> {
        Self::scan(source, false)
    }
    /// Open an explicitly lossy BPL1 recording. The digest identifies reconstructed bytes.
    pub fn open_lossy(source: R) -> io::Result<Self> {
        Self::scan(source, true)
    }
    pub fn loss_basis_points(&self) -> Option<u16> {
        self.loss
    }
    fn scan(mut source: R, lossy: bool) -> io::Result<Self> {
        source.rewind()?;
        let (layout, loss) = detect(&mut source)?;
        if lossy && (loss.is_none() || layout.0 != 2) {
            return Err(bad());
        }
        let lossy = loss.is_some();
        let mut hash = Sha256::new();
        let mut entries = Vec::new();
        let mut size = 0u64;
        loop {
            let offset = source.stream_position()?;
            let Some(data) = block(&mut source, layout.0, layout.1, lossy)? else {
                break;
            };
            entries.push(Entry {
                offset,
                start: size,
                digest: Sha256::digest(&data).into(),
            });
            size = size.checked_add(data.len() as u64).ok_or_else(bad)?;
            hash.update(data);
        }
        let hash = trailer(&mut source, hash)?;
        Ok(Self {
            source,
            entries,
            size,
            hash,
            layout,
            loss,
            cache: None,
        })
    }
    /// SHA-256 of decoded bytes. Only lossless streams reproduce the original.
    pub fn sha256(&self) -> [u8; 32] {
        self.hash
    }
    pub fn byte_len(&self) -> u64 {
        self.size
    }
    /// Read exactly buf.len() bytes from the decoded signal at a byte offset.
    pub fn read_at(&mut self, mut pos: u64, mut buf: &mut [u8]) -> io::Result<()> {
        if pos > self.size || buf.len() as u64 > self.size - pos {
            return Err(bad());
        }
        while !buf.is_empty() {
            let i = self.entries.partition_point(|entry| entry.start <= pos) - 1;
            let entry = &self.entries[i];
            if self.cache.as_ref().map(|x| x.0) != Some(i) {
                self.source.seek(SeekFrom::Start(entry.offset))?;
                let data = block(
                    &mut self.source,
                    self.layout.0,
                    self.layout.1,
                    self.loss.is_some(),
                )?
                .ok_or_else(bad)?;
                if Sha256::digest(&data)[..] != entry.digest {
                    return Err(bad());
                }
                self.cache = Some((i, data))
            }
            let start = (pos - entry.start) as usize;
            let chunk = &self.cache.as_ref().unwrap().1[start..];
            let take = buf.len().min(chunk.len());
            buf[..take].copy_from_slice(&chunk[..take]);
            buf = &mut buf[take..];
            pos += take as u64;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        for w in 1..=8 {
            for ch in [1, 2, 20, 255] {
                let mut x = 1u64;
                let data: Vec<_> = (0..10003)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        x as u8
                    })
                    .collect();
                assert_eq!(
                    transform(&transform(&data, w, ch, false), w, ch, true),
                    data
                );
                let mut packed = vec![];
                encode(&data[..], &mut packed, w, ch).unwrap();
                let mut decoded = vec![];
                decode(&packed[..], &mut decoded).unwrap();
                assert_eq!(data, decoded);
            }
        }
    }
    #[test]
    fn integrity() {
        for data in [
            vec![],
            vec![3; 1],
            vec![0; BLOCK + 3],
            (0..300000i32).flat_map(i32::to_le_bytes).collect(),
        ] {
            let mut b = vec![];
            encode(&data[..], &mut b, 4, 3).unwrap();
            let mut out = vec![];
            decode(&b[..], &mut out).unwrap();
            assert_eq!(data, out);
            for i in [0, 4, b.len() - 1] {
                let mut v = b.clone();
                v[i] ^= 255;
                assert!(decode(&v[..], io::sink()).is_err())
            }
            assert!(decode(&b[..b.len() - 1], io::sink()).is_err());
            b.push(0);
            assert!(decode(&b[..], io::sink()).is_err());
        }
    }
}
