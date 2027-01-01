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

const USAGE:&str="usage: biosignal-codec train-spatial CHANNELS natural|ordered|rice|ans|table|table-ar|eco|archive [CAP_BYTES] | pack-trained|pack-upload CHANNELS CAP_BYTES MODEL | repack-upload CAP_BYTES MODEL | expand-upload | pack-spatial CHANNELS CAP_BYTES [device|device-rice|tuned|search|ordered|window|global|adaptive|packed|joint|wavelet|ans|joint-ans] | repack-spatial CAP_BYTES [device|device-rice|tuned|search|ordered|window|global|adaptive|packed|joint|wavelet|ans|joint-ans] | repack|repack-extended CAP_BYTES | pack-blocks|pack-extended|pack-split|pack-dense WIDTH CHANNELS CAP_BYTES | pack-adaptive CHANNELS LOSS_PERCENT CAP_BYTES | index FILE | windows FILE [INDEX SHA256] | pack WIDTH CHANNELS | convert-i16 LOSS_PERCENT | convert-f32 LOSS_PERCENT FRAMES | convert-f32-payload LOSS_PERCENT FRAMES CHANNELS PREFIX_BYTES | unpack-lossless | unpack | windows FILE | pack-lossy-i16 CHANNELS LOSS_PERCENT | quantize-i16 CHANNELS LOSS_PERCENT | unpack-lossy | windows-lossy FILE";
fn spatial_mode(s: &str) -> io::Result<biosignal_codec::SpatialMode> {
    use biosignal_codec::SpatialMode::*;
    match s {
        "device" => Ok(Device),
        "device-rice" => Ok(DeviceRice),
        "tuned" => Ok(Tuned),
        "search" => Ok(Search),
        "ordered" => Ok(Ordered),
        "window" => Ok(Window),
        "global" => Ok(Global),
        "adaptive" => Ok(Adaptive),
        "packed" => Ok(Packed),
        "joint" => Ok(Joint),
        "wavelet" => Ok(Wavelet),
        "ans" => Ok(Ans),
        "joint-ans" => Ok(JointAns),
        _ => Err(io::Error::other(USAGE)),
    }
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let input = BufReader::new(io::stdin().lock());
    let mut out = BufWriter::new(io::stdout().lock());
    use biosignal_codec::trained::{self, Mode, Model};
    use std::io::Read;
    match args.as_slice() {
        [op, c, mode, extra @ ..]
            if op == "train-spatial"
                && (extra.is_empty()
                    || (matches!(mode.as_str(), "eco" | "archive") && extra.len() == 1)) =>
        {
            let mode = match mode.as_str() {
                "natural" => Mode::Natural,
                "ordered" => Mode::Ordered,
                "eco" => Mode::Eco,
                "archive" => Mode::Archive,
                "table" => Mode::Table,
                "table-ar" => Mode::TableAr,
                "rice" => Mode::Rice,
                "ans" => Mode::Ans,
                _ => return Err(io::Error::other(USAGE)),
            };
            let mut raw = vec![];
            input.take(16 * 1024 * 1024 + 1).read_to_end(&mut raw)?;
            let ch = c.parse().unwrap_or(0);
            let model = if let [cap] = extra {
                if matches!(mode, Mode::Archive) {
                    Model::train_archive(&raw, ch, cap.parse().unwrap_or(0))?
                } else {
                    Model::train_eco(&raw, ch, cap.parse().unwrap_or(0))?
                }
            } else {
                Model::train(&raw, ch, mode)?
            };
            out.write_all(&model.to_bytes())?;
            out.flush()
        }
        [op, c, cap, path] if op == "pack-trained" || op == "pack-upload" => {
            let mut bytes = vec![];
            File::open(path)?.take(8193).read_to_end(&mut bytes)?;
            let model = Model::from_bytes(&bytes)?;
            if model.channels() != c.parse().unwrap_or(0) {
                return Err(io::Error::other("model channel count mismatch"));
            }
            model.encode(input, out, cap.parse().unwrap_or(0), op == "pack-upload")
        }
        [op, cap, path] if op == "repack-upload" => {
            let mut bytes = vec![];
            File::open(path)?.take(8193).read_to_end(&mut bytes)?;
            let model = Model::from_bytes(&bytes)?;
            biosignal_codec::convert::repack_upload(input, out, cap.parse().unwrap_or(0), &model)
        }
        [op] if op == "expand-upload" => trained::expand(input, out),
        [op, c, cap, mode] if op == "pack-spatial" => biosignal_codec::encode_spatial_with(
            input,
            out,
            c.parse().unwrap_or(0),
            cap.parse().unwrap_or(0),
            spatial_mode(mode)?,
        ),
        [op, cap, mode] if op == "repack-spatial" => biosignal_codec::convert::repack_spatial_with(
            input,
            out,
            cap.parse().unwrap_or(0),
            spatial_mode(mode)?,
        ),
        [op, c, cap] if op == "pack-spatial" => biosignal_codec::encode_spatial(
            input,
            out,
            c.parse().unwrap_or(0),
            cap.parse().unwrap_or(0),
        ),
        [op, cap] if op == "repack-spatial" => {
            biosignal_codec::convert::repack_spatial(input, out, cap.parse().unwrap_or(0))
        }
        [op, cap] if op == "repack" || op == "repack-extended" => biosignal_codec::convert::repack(
            input,
            out,
            cap.parse().unwrap_or(0),
            op == "repack-extended",
        ),
        [op, w, c, cap] if op == "pack-split" || op == "pack-dense" => {
            biosignal_codec::encode_adaptive(
                input,
                out,
                w.parse().unwrap_or(0),
                c.parse().unwrap_or(0),
                cap.parse().unwrap_or(0),
                op == "pack-dense",
            )
        }
        [op, w, c, cap] if op == "pack-blocks" || op == "pack-extended" => {
            biosignal_codec::encode_blocks(
                input,
                out,
                w.parse().unwrap_or(0),
                c.parse().unwrap_or(0),
                cap.parse().unwrap_or(0),
                op == "pack-extended",
            )
        }
        [op, c, pct, cap] if op == "pack-adaptive" => biosignal_codec::lossy::adaptive(
            input,
            out,
            c.parse().unwrap_or(0),
            basis_points(pct)?,
            cap.parse().unwrap_or(0),
        ),
        [op, path] if op == "index" => {
            let mut idx = biosignal_codec::Indexed::open(BufReader::new(File::open(path)?))?;
            out.write_all(&idx.sidecar()?)?;
            out.flush()
        }

        [op, w, c] if op == "pack" => {
            biosignal_codec::encode(input, out, w.parse().unwrap_or(0), c.parse().unwrap_or(0))
        }
        [op, c, percent] if op == "pack-lossy-i16" || op == "quantize-i16" => {
            biosignal_codec::lossy::encode_with_splines(
                input,
                out,
                c.parse().unwrap_or(0),
                basis_points(percent)?,
                op == "pack-lossy-i16",
            )
        }
        [op, percent] if op == "convert-i16" => {
            biosignal_codec::convert::i16(input, out, basis_points(percent)?)
        }
        [op, percent, frames, ch, offset] if op == "convert-f32-payload" => {
            biosignal_codec::convert::f32_payload(
                input,
                out,
                basis_points(percent)?,
                frames.parse().unwrap_or(0),
                ch.parse().unwrap_or(0),
                offset.parse().unwrap_or(0),
            )
        }
        [op, percent, frames] if op == "convert-f32" => biosignal_codec::convert::f32(
            input,
            out,
            basis_points(percent)?,
            frames.parse().unwrap_or(0),
        ),
        [op] if op == "unpack-lossless" => biosignal_codec::decode_lossless(input, out),
        [op] if op == "unpack-lossy" => biosignal_codec::lossy::decode(input, out),
        [op] if op == "unpack" => biosignal_codec::decode(input, out),
        [op, path, extra @ ..]
            if (op == "windows" && matches!(extra.len(), 0 | 2))
                || (op == "windows-lossy" && extra.is_empty()) =>
        {
            let source = BufReader::new(File::open(path)?);
            let mut index = if let [file, digest] = extra {
                if digest.len() != 64 || !digest.is_ascii() {
                    return Err(io::Error::other("expected SHA256 hex"));
                }
                let mut expected = [0; 32];
                for (i, b) in expected.iter_mut().enumerate() {
                    *b = u8::from_str_radix(&digest[2 * i..2 * i + 2], 16)
                        .map_err(|_| io::Error::other("invalid digest"))?;
                }
                biosignal_codec::Indexed::open_indexed(source, &std::fs::read(file)?, expected)?
            } else if op == "windows" {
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
            let mut data = Vec::new();
            for line in input.lines() {
                let line = line?;
                let invalid = || io::Error::other("invalid byte ranges");
                let mut ranges = Vec::new();
                let mut total = 0usize;
                for pair in line.split(',') {
                    let (a, b) = pair.split_once(' ').ok_or_else(invalid)?;
                    let n = b.parse::<usize>().map_err(|_| invalid())?;
                    total = total.checked_add(n).ok_or_else(invalid)?;
                    if total > 16 * 1024 * 1024 || ranges.len() >= 4096 {
                        return Err(invalid());
                    }
                    ranges.push((a.parse::<u64>().map_err(|_| invalid())?, n));
                }
                data.resize(total, 0);
                let mut rest = &mut data[..];
                let mut requests = Vec::with_capacity(ranges.len());
                for (pos, n) in ranges {
                    let (slice, tail) = rest.split_at_mut(n);
                    rest = tail;
                    requests.push((pos, slice));
                }
                index.read_many_into(&mut requests)?;
                out.write_all(&data)?;
                out.flush()?;
            }
            Ok(())
        }
        _ => Err(io::Error::other(USAGE)),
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
