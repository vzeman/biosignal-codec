use biosignal_codec::{lossy, Indexed};
use std::io::Cursor;
fn pack(samples: &[i16], channels: usize, bp: u16, splines: bool) -> Vec<u8> {
    let bytes: Vec<_> = samples.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut blob = vec![];
    lossy::encode_with_splines(&bytes[..], &mut blob, channels, bp, splines).unwrap();
    blob
}
fn decode(blob: &[u8]) -> Vec<i16> {
    let mut bytes = vec![];
    lossy::decode(blob, &mut bytes).unwrap();
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| i16::from_le_bytes(*p))
        .collect()
}
fn verify(samples: &[i16], ch: usize, bp: u16) {
    let blob = pack(samples, ch, bp, true);
    let output = decode(&blob);
    assert_eq!(samples.len(), output.len());
    for (x, y) in samples
        .chunks(1048576 / (2 * ch) * ch)
        .zip(output.chunks(1048576 / (2 * ch) * ch))
    {
        for c in 0..ch {
            let mut s = 0.;
            let mut n = 0.;
            let mut e = 0.;
            let mut peak = 0f64;
            for (&a, &b) in x.iter().zip(y).skip(c).step_by(ch) {
                assert_eq!(a == i16::MIN, b == i16::MIN);
                if a == i16::MIN {
                    continue;
                }
                let d = f64::from(a) - f64::from(b);
                s += f64::from(a);
                n += 1.;
                e += d * d;
                peak = peak.max(d.abs());
            }
            if n == 0. {
                continue;
            }
            let energy = x
                .iter()
                .skip(c)
                .step_by(ch)
                .filter(|&&a| a != i16::MIN)
                .map(|&a| (f64::from(a) - s / n).powi(2))
                .sum::<f64>();
            let budget = energy * (f64::from(bp) / 10000.).powi(2);
            assert!(e <= budget + 1e-8);
            assert!(n * peak * peak <= 16. * budget + 1e-8);
        }
    }
}
#[test]
fn bounds() {
    let mut state = 1u32;
    let x: Vec<i16> = (0..20003)
        .flat_map(|i| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            [
                if i % 123 == 0 {
                    i16::MIN
                } else {
                    (state >> 16) as i16
                },
                30000 + (i % 7) as i16,
                42,
                i16::MIN,
                if i == 9000 { 32767 } else { 0 },
            ]
        })
        .collect();
    for bp in [0, 1, 25, 100, 250, 10000] {
        verify(&x, 5, bp)
    }
    assert_eq!(decode(&pack(&x, 5, 0, true)), x);
    assert_ne!(decode(&pack(&x, 5, 100, true)), x);
}
#[test]
fn spline_and_index() {
    let x: Vec<i16> = (0..530007)
        .map(|i| ((i as f64 / 160.).sin() * 26000.) as i16)
        .collect();
    verify(&x, 1, 100);
    let blob = pack(&x, 1, 100, true);
    assert!(blob.len() < pack(&x, 1, 100, false).len());
    assert_eq!(blob[47], 3);
    assert!(u16::from_le_bytes([blob[48], blob[49]]) > 1);
    let samples = decode(&blob);
    let mut index = Indexed::open_lossy(Cursor::new(&blob)).unwrap();
    assert_eq!(index.loss_basis_points(), Some(100));
    let bytes: Vec<_> = samples.iter().flat_map(|x| x.to_le_bytes()).collect();
    for start in [1048571, 19, 0] {
        let mut b = [0; 45];
        index.read_at(start, &mut b).unwrap();
        assert_eq!(&b[..], &bytes[start as usize..start as usize + 45]);
    }
}
#[test]
fn framing() {
    let x = pack(&[12, 13, 14], 1, 100, true);
    assert!(biosignal_codec::decode_lossless(&x[..], std::io::sink()).is_err());
    assert_eq!(
        Indexed::open(Cursor::new(&x)).unwrap().loss_basis_points(),
        Some(100)
    );
    for i in [0, 4, 5, 9, 38, 39, 47, x.len() - 1] {
        let mut v = x.clone();
        v[i] ^= 1;
        assert!(lossy::decode(&v[..], std::io::sink()).is_err());
    }
    for i in 0..x.len() {
        assert!(lossy::decode(&x[..i], std::io::sink()).is_err())
    }
    assert!(lossy::encode(&[0, 1][..], std::io::sink(), 2, 100).is_err());
    assert!(lossy::encode(&[][..], std::io::sink(), 1, 10001).is_err());
    assert!(lossy::encode(&[][..], std::io::sink(), 0, 1).is_err());
    assert!(decode(&pack(&[], 1, 100, true)).is_empty());
}

#[test]
fn malformed_spline_headers() {
    let x: Vec<i16> = (0..10000)
        .map(|i| ((i as f64 / 160.).sin() * 26000.) as i16)
        .collect();
    let blob = pack(&x, 1, 100, true);
    assert_eq!(blob[47], 3);
    for range in [48..50, 50..52, 52..56] {
        let mut v = blob.clone();
        v[range].fill(0);
        assert!(lossy::decode(&v[..], std::io::sink()).is_err());
        assert!(Indexed::open_lossy(Cursor::new(v)).is_err());
    }
}
