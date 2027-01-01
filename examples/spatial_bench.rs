//! Release-mode in-memory EEG benchmark. Input paths are raw 64-channel i16.
use biosignal_codec::{decode, encode_blocks, encode_spatial, Indexed};
use std::io::{Cursor, Result};
use std::time::Instant;

fn median(mut t: [u128; 5]) -> u128 {
    t.sort_unstable();
    t[2]
}
fn main() -> Result<()> {
    println!("record,cap,profile,raw,stored,spatial_blocks,blocks,encode_us,decode_us,single_us,batch_us");
    for path in std::env::args().skip(1) {
        let raw = std::fs::read(&path)?;
        let name = std::path::Path::new(&path)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap();
        const WINDOW: usize = 640 * 128;
        assert!(raw.len().is_multiple_of(128) && raw.len() >= WINDOW);
        let mut seed = 123u64;
        let offsets: Vec<_> = (0..128)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed as usize % ((raw.len() - WINDOW) / 128 + 1)) * 128
            })
            .collect();
        for cap in [1048576, 65536] {
            for spatial in [false, true] {
                let mut times = [[0u128; 5]; 4];
                let mut packed = vec![];
                let mut decoded = Vec::with_capacity(raw.len());
                let mut batch = vec![0; WINDOW * 32];
                for trial in 0..6 {
                    let mut sample = [0; 4];
                    packed.clear();
                    let t = Instant::now();
                    if spatial {
                        encode_spatial(&raw[..], &mut packed, 64, cap)?;
                    } else {
                        encode_blocks(&raw[..], &mut packed, 2, 64, cap, false)?;
                    }
                    sample[0] = t.elapsed().as_micros();
                    decoded.clear();
                    let t = Instant::now();
                    decode(&packed[..], &mut decoded)?;
                    sample[1] = t.elapsed().as_micros();
                    assert!(raw == decoded);
                    for (i, count) in [1, 32].into_iter().enumerate() {
                        let mut reader = Indexed::open(Cursor::new(&packed))?;
                        let mut elapsed = std::time::Duration::ZERO;
                        for requests in offsets.chunks(count) {
                            let mut buffers: Vec<_> = requests
                                .iter()
                                .zip(batch.chunks_exact_mut(WINDOW))
                                .map(|(&pos, b)| (pos as u64, b))
                                .collect();
                            let t = Instant::now();
                            if count == 1 {
                                reader.read_at(requests[0] as u64, buffers[0].1)?;
                            } else {
                                reader.read_many_into(&mut buffers)?;
                            }
                            elapsed += t.elapsed();
                            for (pos, b) in buffers {
                                assert!(*b == raw[pos as usize..pos as usize + WINDOW]);
                            }
                        }
                        sample[2 + i] = elapsed.as_micros();
                    }
                    if trial > 0 {
                        for (row, v) in times.iter_mut().zip(sample) {
                            row[trial - 1] = v;
                        }
                    }
                }
                let mut p = 6;
                let (mut used, mut blocks) = (0, 0);
                while p < packed.len() - 36 {
                    used += usize::from(packed[p + 8] == 7);
                    blocks += 1;
                    p += 9 + u32::from_le_bytes(packed[p + 4..p + 8].try_into().unwrap()) as usize;
                }
                let [enc, dec, single, many] = times.map(median);
                let profile = if spatial { "spatial" } else { "bps" };
                println!(
                    "{name},{cap},{profile},{},{},{used},{blocks},{enc},{dec},{single},{many}",
                    raw.len(),
                    packed.len()
                );
            }
        }
    }
    Ok(())
}
