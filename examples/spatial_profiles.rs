//! Native benchmark on verified 64-channel EEG fixtures from eeg_profiles.py.
use biosignal_codec::{decode, encode_spatial_with, Indexed, SpatialMode};
use std::io::Cursor;
use std::time::Instant;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("fixture directory"));
    let advanced = std::env::args().nth(2).as_deref() == Some("--advanced");
    let modes: &[SpatialMode] = if advanced {
        use SpatialMode::*;
        &[
            Tuned, Window, Ordered, Global, Joint, Wavelet, Ans, JointAns,
        ]
    } else {
        &[
            SpatialMode::Standard,
            SpatialMode::Tuned,
            SpatialMode::Search,
            SpatialMode::Ordered,
        ]
    };
    if advanced {
        println!(
            "record,cap,mode,raw,stored,blocks,m7,m8,m9,m11,m15,m16,encode_us,decode_us,batch_us"
        );
    } else {
        println!("record,cap,mode,raw,stored,ordered_blocks,encode_us,decode_us,batch_us");
    }
    for s in 1..=3 {
        for r in [1, 3, 4] {
            let name = format!("S00{s}R0{r}");
            let raw = std::fs::read(dir.join(format!("{name}.i16"))).unwrap();
            let mut batch = vec![0u8; 32 * 81920];
            let mut seed = 123u64;
            let offsets: Vec<_> = (0..128)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed as usize % ((raw.len() - 81920) / 128 + 1)) * 128
                })
                .collect();
            for cap in [1048576, 65536] {
                let mut files = vec![vec![]; modes.len()];
                let mut times = vec![[[0u128; 5]; 3]; modes.len()];
                let mut decoded = Vec::with_capacity(raw.len());
                for trial in 0..6 {
                    for i in 0..modes.len() {
                        let j = (i + trial) % modes.len();
                        let data = &mut files[j];
                        data.clear();
                        let t = Instant::now();
                        encode_spatial_with(&raw[..], &mut *data, 64, cap, modes[j]).unwrap();
                        let enc = t.elapsed().as_micros();
                        decoded.clear();
                        let t = Instant::now();
                        decode(&data[..], &mut decoded).unwrap();
                        let dec = t.elapsed().as_micros();
                        assert!(decoded == raw);
                        let mut reader = Indexed::open(Cursor::new(&data)).unwrap();
                        let mut elapsed = std::time::Duration::ZERO;
                        for chunk in offsets.chunks(32) {
                            let mut requests: Vec<_> = chunk
                                .iter()
                                .zip(batch.chunks_exact_mut(81920))
                                .map(|(p, b)| (*p as u64, b))
                                .collect();
                            let t = Instant::now();
                            reader.read_many_into(&mut requests).unwrap();
                            elapsed += t.elapsed();
                            for (p, b) in requests {
                                assert!(*b == raw[p as usize..p as usize + 81920]);
                            }
                        }
                        if trial > 0 {
                            for (a, v) in times[j].iter_mut().zip([enc, dec, elapsed.as_micros()]) {
                                a[trial - 1] = v;
                            }
                        }
                    }
                }
                for (j, data) in files.iter().enumerate() {
                    if !advanced && j > 0 {
                        assert!(data.len() <= files[j - 1].len());
                    }
                    let [enc, dec, bat] = times[j].map(|mut t| {
                        t.sort_unstable();
                        t[2]
                    });
                    let mut pos = 6;
                    let mut tags = [0; 256];
                    while pos < data.len() - 36 {
                        tags[data[pos + 8] as usize] += 1;
                        pos += 9 + u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap())
                            as usize;
                    }
                    let counts = if advanced {
                        format!(
                            "{},{},{},{},{},{},{}",
                            tags.iter().sum::<usize>(),
                            tags[7],
                            tags[8],
                            tags[9],
                            tags[11],
                            tags[15],
                            tags[16]
                        )
                    } else {
                        tags[8].to_string()
                    };
                    println!(
                        "{name},{cap},{:?},{},{},{counts},{enc},{dec},{bat}",
                        modes[j],
                        raw.len(),
                        data.len()
                    );
                }
            }
        }
    }
}
