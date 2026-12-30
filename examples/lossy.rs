//! Run with cargo run --release --example lossy
use biosignal_codec::{lossy, Indexed};
use std::io::{self, Cursor};

fn main() -> io::Result<()> {
    let raw: Vec<u8> = (0..64000)
        .map(|i| ((i as f64 / 80.).sin() * 20000.) as i16)
        .flat_map(i16::to_le_bytes)
        .collect();
    let mut blob = vec![];
    lossy::encode(&raw[..], &mut blob, 1, 100)?; // 100 basis points = 1%
    let mut reader = Indexed::open_lossy(Cursor::new(&blob))?;
    assert_eq!(reader.loss_basis_points(), Some(100));
    let mut window = [0; 512];
    reader.read_at(2048, &mut window)?;
    let mut restored = vec![];
    lossy::decode(&blob[..], &mut restored)?;
    assert_eq!(window, restored[2048..2560]);
    println!("{} original bytes, {} stored", raw.len(), blob.len());
    Ok(())
}
