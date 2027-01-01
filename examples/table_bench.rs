//! Run through benchmarks/eeg_tables.py for checksum-verified fixtures.
use biosignal_codec::{
    decode,
    trained::{Mode, Model},
};
use std::{path::PathBuf, time::Instant};
fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("fixture directory"));
    let mut files = vec![];
    let mut training = vec![];
    for s in 1..=3 {
        let read = |r| std::fs::read(dir.join(format!("S00{s}R0{r}.i16"))).unwrap();
        training.push(read(1));
        for r in [3, 4] {
            files.push(read(r));
        }
    }
    println!("cap,profile,raw,stored,encode_us,decode_us");
    for cap in [32768, 65536, 1048576] {
        let models: Vec<_> = training
            .iter()
            .map(|x| {
                [
                    Model::train_eco(x, 64, cap).unwrap(),
                    Model::train(x, 64, Mode::Table).unwrap(),
                    Model::train(x, 64, Mode::TableAr).unwrap(),
                ]
            })
            .collect();
        let mut times = [[[0u128; 5]; 2]; 3];
        let mut bytes = [0; 3];
        for trial in 0..6 {
            for m in 0..3 {
                let j = (m + trial) % 3;
                let (mut enc, mut dec, mut size) = (0, 0, 0);
                for (i, raw) in files.iter().enumerate() {
                    let mut blob = Vec::new();
                    let start = Instant::now();
                    models[i / 2][j]
                        .encode(&raw[..], &mut blob, cap, true)
                        .unwrap();
                    enc += start.elapsed().as_micros();
                    size += blob.len();
                    let mut out = Vec::new();
                    let start = Instant::now();
                    decode(&blob[..], &mut out).unwrap();
                    dec += start.elapsed().as_micros();
                    assert!(&out == raw);
                }
                if trial > 0 {
                    times[j][0][trial - 1] = enc;
                    times[j][1][trial - 1] = dec;
                }
                bytes[j] = size;
            }
        }
        for j in 0..3 {
            let [enc, dec] = times[j].map(|mut x| {
                x.sort();
                x[2]
            });
            println!(
                "{cap},{},{},{},{enc},{dec}",
                ["eco", "table", "table-ar"][j],
                files.iter().map(Vec::len).sum::<usize>(),
                bytes[j]
            );
        }
    }
}
