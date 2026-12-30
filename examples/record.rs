use biosignal_codec::{decode, encode, Indexed};
use std::io::{Cursor, Result};
fn main() -> Result<()> {
    // Synthetic paired sensor readings, signed 16-bit little-endian.
    let mut samples = Vec::new();
    for t in 0..400_000 {
        for period in [125.0, 41.0] {
            samples.extend_from_slice(&((1000.0 * (t as f64 / period).sin()) as i16).to_le_bytes());
        }
    }
    let mut bps = Vec::new();
    encode(&samples[..], &mut bps, 2, 2)?;
    let mut index = Indexed::open(Cursor::new(&bps))?;
    let mut window = [0; 400];
    index.read_at(4 * 250_000, &mut window)?;
    assert_eq!(window[..], samples[1_000_000..1_000_400]);
    let mut recovered = Vec::new();
    decode(&bps[..], &mut recovered)?;
    assert_eq!(samples, recovered);
    println!("{} original bytes, {} stored", samples.len(), bps.len());
    Ok(())
}
