use super::*;

impl<R: Read + Seek> Indexed<R> {
    /// Read into caller-owned buffers in block order. Discard all outputs on error.
    pub fn read_many_into(&mut self, requests: &mut [(u64, &mut [u8])]) -> io::Result<()> {
        let mut parts = Vec::new();
        for (j, (start, buf)) in requests.iter().enumerate() {
            let mut pos = *start;
            if pos > self.size || buf.len() as u64 > self.size - pos {
                return Err(bad());
            }
            let end = pos + buf.len() as u64;
            while pos < end {
                let next = self.entries.partition_point(|e| e.start <= pos);
                let stop = self.entries.get(next).map_or(end, |e| end.min(e.start));
                parts.push((pos, j, (pos - start) as usize, (stop - start) as usize));
                pos = stop;
            }
        }
        parts.sort_unstable();
        for (pos, j, a, b) in parts {
            self.read_at(pos, &mut requests[j].1[a..b])?;
        }
        Ok(())
    }

    /// Save this verified index. Pin SHA-256 of these bytes outside the file.
    pub fn sidecar(&mut self) -> io::Result<Vec<u8>> {
        let mut out = b"BPI1".to_vec();
        out.extend(self.source.seek(SeekFrom::End(0))?.to_le_bytes());
        out.extend(self.size.to_le_bytes());
        out.extend(self.hash);
        out.extend([
            self.layout.0 as u8,
            self.layout.1 as u8,
            u8::from(self.kind == Kind::Extended),
        ]);
        out.extend(self.loss.unwrap_or(u16::MAX).to_le_bytes());
        for e in &self.entries {
            out.extend(e.offset.to_le_bytes());
            out.extend(e.start.to_le_bytes());
            out.extend(e.digest);
        }
        Ok(out)
    }

    /// Lazy verification. The expected sidecar digest must come from a trusted manifest.
    /// Untouched blocks are not verified. Use open() for full verification.
    pub fn open_indexed(mut source: R, data: &[u8], expected: [u8; 32]) -> io::Result<Self> {
        if data.len() < 57
            || &data[..4] != b"BPI1"
            || !(data.len() - 57).is_multiple_of(48)
            || Sha256::digest(data)[..] != expected
        {
            return Err(bad());
        }
        let num = |s: &[u8]| u64::from_le_bytes(s[..8].try_into().unwrap());
        let len = num(&data[4..]);
        let size = num(&data[12..]);
        let hash = data[20..52].try_into().unwrap();
        source.rewind()?;
        let (layout, loss, kind) = detect(&mut source)?;
        let mut offset = source.stream_position()?;
        if data[52..55]
            != [
                layout.0 as u8,
                layout.1 as u8,
                u8::from(kind == Kind::Extended),
            ]
            || data[55..57] != loss.unwrap_or(u16::MAX).to_le_bytes()
            || len < offset + 36
            || source.seek(SeekFrom::End(0))? != len
        {
            return Err(bad());
        }
        source.seek(SeekFrom::End(-36))?;
        let mut end = [0; 36];
        source.read_exact(&mut end)?;
        if end[..4] != [0; 4] || end[4..] != data[20..52] {
            return Err(bad());
        }
        let mut entries = Vec::new();
        let mut start = 0;
        for row in data[57..].chunks_exact(48) {
            let next = num(row);
            let pos = num(&row[8..]);
            if (entries.is_empty() && (next != offset || pos != 0))
                || (!entries.is_empty()
                    && (next <= offset || pos <= start || pos - start > BLOCK as u64))
                || next >= len - 36
                || pos >= size
            {
                return Err(bad());
            }
            entries.push(Entry {
                offset: next,
                start: pos,
                digest: row[16..].try_into().unwrap(),
            });
            offset = next;
            start = pos;
        }
        if size - start > BLOCK as u64
            || entries.is_empty() != (size == 0)
            || (size == 0 && offset != len - 36)
        {
            return Err(bad());
        }
        Ok(Self {
            source,
            entries,
            size,
            hash,
            layout,
            loss,
            kind,
            cache: None,
        })
    }
}
