use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let input = BufReader::new(io::stdin().lock());
    let mut out = BufWriter::new(io::stdout().lock());
    match args.as_slice() {
        [op, w, c] if op == "pack" => {
            biosignal_codec::encode(input, out, w.parse().unwrap_or(0), c.parse().unwrap_or(0))
        }
        [op] if op == "unpack" => biosignal_codec::decode(input, out),
        [op, path] if op == "windows" => {
            let mut index = biosignal_codec::Indexed::open(BufReader::new(File::open(path)?))?;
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
            "usage: biosignal-codec pack WIDTH CHANNELS | unpack | windows FILE",
        )),
    }
}
