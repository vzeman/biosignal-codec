//! Paired timing on verified held-out recordings from eeg_trained.py.
use biosignal_codec::{
    decode, encode_spatial_with,
    trained::{Mode, Model},
    SpatialMode,
};
use std::{path::PathBuf, time::Instant};
fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap());
    let mut files = vec![];
    let mut models = vec![];
    for s in 1..=3 {
        let read = |r| std::fs::read(dir.join(format!("S00{s}R0{r}.i16"))).unwrap();
        let train = read(1);
        models.push(
            [Mode::Natural, Mode::Ordered, Mode::Rice, Mode::Ans]
                .map(|mode| Model::train(&train, 64, mode).unwrap()),
        );
        for r in [3, 4] {
            files.push(read(r));
        }
    }
    println!("cap,profile,raw,stored,encode_us,decode_us");
    let names = [
        "device",
        "device-rice",
        "natural",
        "ordered",
        "rice",
        "ans",
        "upload-natural",
        "upload-ordered",
        "upload-rice",
        "upload-ans",
    ];
    for cap in [65536, 262144] {
        let mut times = [[[0u128; 5]; 2]; 10];
        let mut sizes = [0; 10];
        for t in 0..6 {
            for m in 0..10 {
                let j = (m + 3 * t) % 10;
                let (mut enc, mut dec, mut size) = (0, 0, 0);
                for (i, raw) in files.iter().enumerate() {
                    let mut blob = Vec::new();
                    let start = Instant::now();
                    if j < 2 {
                        encode_spatial_with(
                            &raw[..],
                            &mut blob,
                            64,
                            cap,
                            [SpatialMode::Device, SpatialMode::DeviceRice][j],
                        )
                        .unwrap();
                    } else {
                        models[i / 2][(j - 2) % 4]
                            .encode(&raw[..], &mut blob, cap, j >= 6)
                            .unwrap();
                    }
                    enc += start.elapsed().as_micros();
                    size += blob.len();
                    let mut out = Vec::new();
                    let start = Instant::now();
                    decode(&blob[..], &mut out).unwrap();
                    dec += start.elapsed().as_micros();
                    assert!(&out == raw);
                }
                if t > 0 {
                    times[j][0][t - 1] = enc;
                    times[j][1][t - 1] = dec;
                }
                sizes[j] = size;
            }
        }
        for j in 0..10 {
            let [enc, dec] = times[j].map(|mut x| {
                x.sort();
                x[2]
            });
            println!(
                "{cap},{},{},{},{enc},{dec}",
                names[j],
                files.iter().map(Vec::len).sum::<usize>(),
                sizes[j]
            );
        }
    }
}
