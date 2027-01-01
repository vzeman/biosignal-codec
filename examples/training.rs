//! Reproducible in-memory BPS1 experiment. No production format changes.
use biosignal_codec::{decode_lossless, encode, Indexed};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Result};
use std::time::Instant;

fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state as usize
}

fn synthetic() -> Vec<u8> {
    let mut seed = 42;
    let mut data = Vec::new();
    for t in 0..524288 {
        for c in 0..8 {
            let wave = 3000. * (t as f64 * (0.03 + c as f64 * 0.003)).sin();
            let noise = (random(&mut seed) % 17) as i16 - 8;
            data.extend(((wave as i16) + noise).to_le_bytes());
        }
    }
    data
}

// Concatenate independent BPS1 block lists, retaining just one header and trailer.
fn pack(raw: &[u8], ch: usize, cap: usize) -> Result<Vec<u8>> {
    let mut stream = Vec::new();
    for chunk in raw.chunks(cap) {
        let mut part = Vec::new();
        encode(chunk, &mut part, 2, ch)?;
        let start = if stream.is_empty() { 0 } else { 6 };
        stream.extend_from_slice(&part[start..part.len() - 36]);
    }
    stream.extend(0u32.to_le_bytes());
    stream.extend(Sha256::digest(raw));
    Ok(stream)
}

// Extra reversible difference before BPS1. This is a size probe only.
fn difference(data: &mut [u8], ch: usize, cap: usize, inverse: bool) {
    for chunk in data.chunks_mut(cap) {
        let mut prev = vec![0i16; ch];
        for (i, pair) in chunk.chunks_exact_mut(2).enumerate() {
            let x = i16::from_le_bytes([pair[0], pair[1]]);
            let p = &mut prev[i % ch];
            let y = if inverse {
                x.wrapping_add(*p)
            } else {
                x.wrapping_sub(*p)
            };
            *p = if inverse { y } else { x };
            pair.copy_from_slice(&y.to_le_bytes());
        }
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (raw, ch) = match args.as_slice() {
        [] => (synthetic(), 8),
        [file, channels] => (
            std::fs::read(file)?,
            channels.parse::<usize>().expect("channels"),
        ),
        _ => panic!("expected [raw-i16-file channels]"),
    };
    assert!((1..=255).contains(&ch));
    let stride = 2 * ch;
    let window = 1024 * stride;
    assert!(raw.len().is_multiple_of(stride) && raw.len() >= window);
    let mut seed = 123;
    let offsets: Vec<_> = (0..256)
        .map(|_| random(&mut seed) % ((raw.len() - window) / stride + 1) * stride)
        .collect();
    let mut grouped = offsets.clone();
    for batch in grouped.chunks_mut(64) {
        batch.sort_unstable();
    }
    println!("raw_bytes,cap_bytes,bps_bytes,extra_delta_bytes,open_ms,random_ms,sorted_ms");
    for kib in [1024, 256, 64] {
        let cap = kib * 1024 / stride * stride;
        let stream = pack(&raw, ch, cap)?;
        let mut restored = Vec::new();
        decode_lossless(&stream[..], &mut restored)?;
        assert!(restored == raw);
        difference(&mut restored, ch, cap, false);
        let probe = pack(&restored, ch, cap)?;
        restored.clear();
        decode_lossless(&probe[..], &mut restored)?;
        difference(&mut restored, ch, cap, true);
        assert!(restored == raw);
        let mut times_opens = [0u128; 3];
        let mut reads = [[0u128; 3]; 2];
        let mut buf = vec![0; window];
        for (trial, open_time) in times_opens.iter_mut().enumerate() {
            for (i, order) in [&offsets, &grouped].iter().enumerate() {
                let start = Instant::now();
                let mut reader = Indexed::open(Cursor::new(&stream))?;
                if i == 0 {
                    *open_time = start.elapsed().as_micros();
                }
                let start = Instant::now();
                for &offset in order.iter() {
                    reader.read_at(offset as u64, &mut buf)?;
                    assert!(buf == raw[offset..offset + window]);
                }
                reads[i][trial] = start.elapsed().as_micros();
            }
        }
        let [open, random, sorted] = [times_opens, reads[0], reads[1]].map(|mut t| {
            t.sort_unstable();
            t[1] as f64 / 1000.
        });
        println!(
            "{},{},{},{},{open:.2},{random:.2},{sorted:.2}",
            raw.len(),
            cap,
            stream.len(),
            probe.len()
        );
    }
    Ok(())
}
