use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
fn basis_points(value: &str) -> io::Result<u16> {
    let invalid =
        || io::Error::other("expected loss percent from 0 to 100 with at most two decimals");
    let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || frac.len() > 2
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let whole = whole.parse::<u16>().map_err(|_| invalid())?;
    if whole > 100 {
        return Err(invalid());
    }
    let mut digits = frac.bytes().map(|b| u16::from(b - b'0'));
    let bp = whole * 100 + 10 * digits.next().unwrap_or(0) + digits.next().unwrap_or(0);
    if bp > 10000 {
        return Err(invalid());
    }
    Ok(bp)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let input = BufReader::new(io::stdin().lock());
    let mut out = BufWriter::new(io::stdout().lock());
    match args.as_slice() {
        [op, w, c] if op == "pack" => {
            biosignal_codec::encode(input, out, w.parse().unwrap_or(0), c.parse().unwrap_or(0))
        }
        [op, c, percent] if op == "pack-lossy-i16" || op == "quantize-i16" => {
            biosignal_codec::lossy::encode_with_splines(
                input, out, c.parse().unwrap_or(0), basis_points(percent)?, op == "pack-lossy-i16",
            )
        }
        [op,percent] if op=="convert-i16"=>biosignal_codec::convert::i16(input,out,basis_points(percent)?),
        [op,percent,frames,ch,offset] if op=="convert-f32-payload"=>biosignal_codec::convert::f32_payload(input,out,basis_points(percent)?,frames.parse().unwrap_or(0),ch.parse().unwrap_or(0),offset.parse().unwrap_or(0)),
        [op,percent,frames] if op=="convert-f32"=>biosignal_codec::convert::f32(input,out,basis_points(percent)?,frames.parse().unwrap_or(0)),
        [op] if op=="unpack-lossless"=>biosignal_codec::decode_lossless(input,out),
        [op] if op == "unpack-lossy" => biosignal_codec::lossy::decode(input, out),
        [op] if op == "unpack" => biosignal_codec::decode(input, out),
        [op, path] if op == "windows" || op == "windows-lossy" => {
            let source = BufReader::new(File::open(path)?);
            let mut index = if op == "windows" {
                biosignal_codec::Indexed::open(source)?
            } else {
                biosignal_codec::Indexed::open_lossy(source)?
            };
            write!(out, "{} ", index.byte_len())?;
            for b in index.sha256() {
                write!(out, "{b:02x}")?
            }
            writeln!(out)?;
            out.flush()?;
            for line in input.lines() {
                let line = line?;
                let invalid = || io::Error::other("expected byte offset and length");
                let (a, b) = line.split_once(' ').ok_or_else(invalid)?;
                let n: usize = b.parse().map_err(|_| invalid())?;
                if n > 16 * 1024 * 1024 {
                    return Err(invalid());
                }
                let mut data = vec![0; n];
                index.read_at(a.parse().map_err(|_| invalid())?, &mut data)?;
                out.write_all(&data)?;
                out.flush()?;
            }
            Ok(())
        }
        _ => Err(io::Error::other(
            "usage: biosignal-codec pack WIDTH CHANNELS | convert-i16 LOSS_PERCENT | convert-f32 LOSS_PERCENT FRAMES | convert-f32-payload LOSS_PERCENT FRAMES CHANNELS PREFIX_BYTES | unpack-lossless | unpack | windows FILE | pack-lossy-i16 CHANNELS LOSS_PERCENT | quantize-i16 CHANNELS LOSS_PERCENT | unpack-lossy | windows-lossy FILE",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percent() {
        for (s, n) in [
            ("0", 0),
            ("0.01", 1),
            ("0.5", 50),
            ("1", 100),
            ("1.23", 123),
            ("100", 10000),
        ] {
            assert_eq!(basis_points(s).unwrap(), n);
        }
        for s in ["-1", "1.234", "100.01", "101", "nan", "NaN", "1e-2", ""] {
            assert!(basis_points(s).is_err());
        }
    }
}
